//! Portable decoding: imagia for pictures, `ffmpeg`/`ffprobe` (when installed) for videos `AVFoundation` cannot open.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use imagia::{Decode, Format, Image};

use super::{CreationDate, VideoInfo};

const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// A Finder-launched app only gets the system PATH, so the usual package manager folders are tried as well.
const TOOL_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];

/// Upright picture (long side at most `max_pixels`, `None` = full size) and the original upright size.
pub fn decode_image(path: &Path, max_pixels: Option<u32>) -> Option<(Image, Option<(u32, u32)>)> {
    catch_unwind(AssertUnwindSafe(|| {
        if let Some(bound) = max_pixels {
            let thumbnail = imagia::thumbnail_file(path, bound, bound).ok()?;
            let size = (thumbnail.original_width, thumbnail.original_height);
            Some((thumbnail.image, Some(size)))
        } else {
            let bytes = imagia::read_file(path, MAX_FILE_BYTES).ok()?;
            let mut decode = Decode::new(&bytes).orient(true).raw_preview(true);
            if let Some(format) = Format::detect(&bytes).or_else(|| Format::from_extension(path.extension()?.to_str()?))
            {
                decode = decode.format(format);
            }
            let image = decode.run().ok()?;
            let size = (image.width(), image.height());
            Some((image, Some(size)))
        }
    }))
    .ok()
    .flatten()
}

pub fn find_tool(name: &str) -> Option<PathBuf> {
    let from_path = std::env::var_os("PATH").map_or_default(|paths| std::env::split_paths(&paths).collect::<Vec<_>>());
    from_path
        .into_iter()
        .chain(TOOL_DIRS.iter().map(PathBuf::from))
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// One upright frame through `ffmpeg`, long side at most `bound`.
pub fn video_frame(path: &Path, bound: u32) -> Option<Image> {
    let ffmpeg = find_tool("ffmpeg")?;
    ["1", "0"].iter().find_map(|seek| {
        let output = Command::new(&ffmpeg)
            .args(["-v", "error", "-ss", seek, "-i"])
            .arg(path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                &format!("scale={bound}:{bound}:force_original_aspect_ratio=decrease"),
                "-f",
                "image2pipe",
                "-vcodec",
                "png",
                "-",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() || output.stdout.is_empty() {
            return None;
        }
        Decode::new(&output.stdout).format(Format::Png).run().ok()
    })
}

/// Size, duration and creation time through `ffprobe`.
pub fn probe_video(path: &Path) -> Option<VideoInfo> {
    let ffprobe = find_tool("ffprobe")?;
    let output = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height:stream_side_data=rotation:stream_tags=rotate:format=duration:format_tags=creation_time",
            "-of",
            "json",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output.status.success().then_some(())?;
    parse_probe(&String::from_utf8_lossy(&output.stdout))
}

pub fn parse_probe(json: &str) -> Option<VideoInfo> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let stream = value.get("streams")?.get(0)?;
    let width = u32::try_from(stream.get("width")?.as_u64()?).ok()?;
    let height = u32::try_from(stream.get("height")?.as_u64()?).ok()?;
    let rotation = stream
        .get("side_data_list")
        .and_then(|list| list.as_array()?.iter().find_map(|item| item.get("rotation")?.as_f64()))
        .or_else(|| stream.get("tags")?.get("rotate")?.as_str()?.parse().ok())
        .unwrap_or(0.0);
    let quarter_turn = (rotation.abs() - 90.0).abs() < 1.0 || (rotation.abs() - 270.0).abs() < 1.0;
    let format = value.get("format");
    let duration_ms = format
        .and_then(|f| f.get("duration")?.as_str()?.parse::<f64>().ok())
        .map(|seconds| (seconds * 1000.0).round() as i64);
    let created = format
        .and_then(|f| f.get("tags")?.get("creation_time")?.as_str())
        .map(|text| CreationDate::Text(text.to_string()));
    Some(VideoInfo {
        width: if quarter_turn { height } else { width },
        height: if quarter_turn { width } else { height },
        duration_ms,
        created,
        location: None,
    })
}
