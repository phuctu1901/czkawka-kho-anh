//! Capture dates: the device's date first, refined by EXIF once the file is on disk, in the same wall-clock form
//! the app indexes (`kho_anh/src/scan/dates.rs`).

use std::{
    fs::File,
    io::Read,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    time::SystemTime,
};

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};

/// Format of every `taken_at` text in this crate, local wall-clock time.
pub const TAKEN_AT_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";
/// Folder for files whose capture date is unknown.
pub const UNDATED_FOLDER: &str = "undated";
/// Camera clocks never set write 0000 or the 1904/1970 epochs.
const MIN_YEAR: i32 = 1971;
/// EXIF of a HEIC may sit anywhere in the file, so images up to this size are read whole.
const MAX_EXIF_READ: u64 = 128 * 1024 * 1024;

fn plausible(date: NaiveDateTime) -> bool {
    (MIN_YEAR..=Local::now().year() + 1).contains(&date.year())
}

pub fn format_taken_at(date: NaiveDateTime) -> String {
    date.format(TAKEN_AT_FORMAT).to_string()
}

pub(crate) fn local_from_unix(seconds: i64) -> Option<NaiveDateTime> {
    let local = DateTime::from_timestamp(seconds, 0)?
        .with_timezone(&Local)
        .naive_local();
    plausible(local).then_some(local)
}

/// The instant a local wall-clock time stands for, used as the modification time of placed files.
pub(crate) fn to_system_time(date: NaiveDateTime) -> Option<SystemTime> {
    Local.from_local_datetime(&date).earliest().map(SystemTime::from)
}

/// `2024/03`, or [`UNDATED_FOLDER`].
pub(crate) fn dated_folder(date: Option<NaiveDateTime>) -> PathBuf {
    date.map_or_else(
        || PathBuf::from(UNDATED_FOLDER),
        |date| PathBuf::from(format!("{:04}", date.year())).join(format!("{:02}", date.month())),
    )
}

/// EXIF `DateTimeOriginal` (`2023:05:01 10:11:12`), kept as the camera's wall-clock time.
fn parse_exif_text(text: &str) -> Option<NaiveDateTime> {
    let numbers: Vec<u32> = text
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .take(6)
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let [year, month, day, hour, minute, second] = numbers.as_slice() else {
        return None;
    };
    let date = NaiveDate::from_ymd_opt(i32::try_from(*year).ok()?, *month, *day)?;
    let date = date.and_time(NaiveTime::from_hms_opt(*hour, *minute, (*second).min(59))?);
    plausible(date).then_some(date)
}

/// Capture date from the EXIF of an image on disk; `None` for videos, huge files and files without EXIF.
pub(crate) fn exif_capture_date(path: &Path) -> Option<NaiveDateTime> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_EXIF_READ + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_EXIF_READ {
        return None;
    }
    // The parser reads untrusted files; a panic there must not take the import down.
    let exif = catch_unwind(AssertUnwindSafe(|| imagia::read_exif(&bytes).ok().flatten()))
        .ok()
        .flatten()?;
    parse_exif_text(&exif.date_time_original()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, TAKEN_AT_FORMAT).unwrap()
    }

    #[test]
    fn exif_text_is_kept_as_wall_clock() {
        assert_eq!(
            parse_exif_text("2023:05:01 10:11:12"),
            Some(date("2023-05-01T10:11:12"))
        );
        assert_eq!(
            parse_exif_text("2023:05:01 10:11:12\0"),
            Some(date("2023-05-01T10:11:12"))
        );
        assert_eq!(parse_exif_text("0000:00:00 00:00:00"), None);
        assert_eq!(parse_exif_text("1904:01:01 00:00:00"), None);
        assert_eq!(parse_exif_text("2023:05:01"), None);
    }

    #[test]
    fn folders_are_year_then_month() {
        assert_eq!(
            dated_folder(Some(date("2024-03-05T10:00:00"))),
            PathBuf::from("2024/03")
        );
        assert_eq!(dated_folder(None), PathBuf::from(UNDATED_FOLDER));
    }

    #[test]
    fn unix_seconds_round_trip_through_local_time() {
        let local = date("2024-03-05T10:00:00");
        let seconds = Local.from_local_datetime(&local).unwrap().timestamp();
        assert_eq!(local_from_unix(seconds), Some(local));
        assert_eq!(local_from_unix(0), None);
        let instant = to_system_time(local).unwrap();
        assert_eq!(DateTime::<Local>::from(instant).timestamp(), seconds);
    }

    /// A JPEG that holds nothing but an EXIF block with `DateTimeOriginal`.
    fn jpeg_with_exif_date(text: &str) -> Vec<u8> {
        assert_eq!(text.len(), 19);
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II*\0");
        tiff.extend_from_slice(&8u32.to_le_bytes());
        // IFD0: one entry pointing at the EXIF IFD.
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x8769u16.to_le_bytes());
        tiff.extend_from_slice(&4u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        // EXIF IFD at 26: DateTimeOriginal, ASCII, 20 bytes at offset 44.
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x9003u16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&20u32.to_le_bytes());
        tiff.extend_from_slice(&44u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(text.as_bytes());
        tiff.push(0);

        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend_from_slice(&u16::try_from(tiff.len() + 8).unwrap().to_be_bytes());
        jpeg.extend_from_slice(b"Exif\0\0");
        jpeg.extend_from_slice(&tiff);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        jpeg
    }

    #[test]
    fn exif_date_is_read_from_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.jpg");
        std::fs::write(&path, jpeg_with_exif_date("2019:07:04 08:09:10")).unwrap();
        assert_eq!(exif_capture_date(&path), Some(date("2019-07-04T08:09:10")));

        let plain = folder.path().join("b.mov");
        std::fs::write(&plain, b"not an image").unwrap();
        assert_eq!(exif_capture_date(&plain), None);
    }
}
