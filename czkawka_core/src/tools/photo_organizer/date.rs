use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::LazyLock,
    time::{SystemTime, UNIX_EPOCH},
};

use regex::Regex;
use serde::Serialize;

/// Date a photo was taken; the month and day are unknown when only a folder name gave the year.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Debug)]
pub struct TakenDate {
    pub year: u16,
    pub month: Option<u8>,
    pub day: Option<u8>,
}

/// Where the date of a file came from, most trustworthy first.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Debug)]
pub enum DateSource {
    Exif,
    FileName,
    FolderName,
    ModificationTime,
}

const MIN_YEAR: u16 = 1990;
/// JPEG keeps EXIF in the first segments; other formats may store it anywhere, so they are read whole.
const JPEG_EXIF_PREFIX: u64 = 256 * 1024;
const MAX_FULL_READ: u64 = 200 * 1024 * 1024;

/// Next year, so clocks a little ahead still pass.
static MAX_YEAR: LazyLock<u16> = LazyLock::new(|| {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or_default(|d| d.as_secs());
    civil_from_unix_seconds(now)
        .and_then(|(year, _, _)| u16::try_from(year + 1).ok())
        .unwrap_or(u16::MAX)
});

impl TakenDate {
    fn new(year: u32, month: Option<u32>, day: Option<u32>) -> Option<Self> {
        let year = u16::try_from(year)
            .ok()
            .filter(|y| (MIN_YEAR..=*MAX_YEAR).contains(y))?;
        let month = match month {
            Some(m @ 1..=12) => Some(u8::try_from(m).ok()?),
            Some(_) => return None,
            None => None,
        };
        let day = match day {
            Some(d @ 1..=31) if month.is_some() => Some(u8::try_from(d).ok()?),
            Some(_) => return None,
            None => None,
        };
        Some(Self { year, month, day })
    }
}

/// Finds the date a photo or video was taken and where it came from.
pub(crate) fn find_taken_date(
    path: &Path,
    modified_date: u64,
    use_modification_time: bool,
) -> Option<(TakenDate, DateSource)> {
    if let Some(date) = date_from_exif(path) {
        return Some((date, DateSource::Exif));
    }
    if let Some(date) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(date_from_file_name)
    {
        return Some((date, DateSource::FileName));
    }
    if let Some(date) = path.parent().and_then(date_from_folders) {
        return Some((date, DateSource::FolderName));
    }
    if use_modification_time {
        return date_from_unix_seconds(modified_date).map(|date| (date, DateSource::ModificationTime));
    }
    None
}

fn is_jpeg(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "jpe" | "jfif"))
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| crate::common::image_extensions::IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

fn date_from_exif(path: &Path) -> Option<TakenDate> {
    if !is_image(path) {
        return None;
    }
    let limit = if is_jpeg(path) { JPEG_EXIF_PREFIX } else { MAX_FULL_READ };
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(limit).read_to_end(&mut bytes).ok()?;
    let exif = imagia::read_exif(&bytes).ok().flatten()?;
    parse_exif_date(&exif.date_time_original()?)
}

/// Parses `YYYY:MM:DD HH:MM:SS`; cameras with an unset clock write zeros, which are rejected.
pub(crate) fn parse_exif_date(text: &str) -> Option<TakenDate> {
    let mut parts = text.trim().split([':', ' ', '-']).map(|p| p.parse::<u32>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    TakenDate::new(year, Some(month), Some(day))
}

/// `IMG_20160209_161249`, `photo_2023-05-12_10-11-12`, `IMG-20190101-WA0001`, `Screenshot 2019.01.02`.
static DATE_IN_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^0-9])((?:19|20)\d{2})[-_.]?(0[1-9]|1[0-2])[-_.]?(0[1-9]|[12]\d|3[01])(?:[^0-9]|$)")
        .expect("Valid regex")
});
/// Milliseconds since 1970 used as a name by many Android apps (`1639471234567.jpg`).
static MILLIS_IN_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^0-9])(1[2-9]\d{11})(?:[^0-9]|$)").expect("Valid regex"));
static YEAR_IN_FOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^0-9])((?:19|20)\d{2})(?:[^0-9]|$)").expect("Valid regex"));

pub(crate) fn date_from_file_name(name: &str) -> Option<TakenDate> {
    if let Some(caps) = DATE_IN_NAME.captures(name) {
        let number = |idx| caps.get(idx).and_then(|m| m.as_str().parse::<u32>().ok());
        return TakenDate::new(number(1)?, number(2), number(3));
    }
    let millis = MILLIS_IN_NAME.captures(name)?.get(1)?.as_str().parse::<u64>().ok()?;
    date_from_unix_seconds(millis / 1000)
}

/// Folders above this depth describe the disk layout rather than the photos.
const FOLDER_YEAR_DEPTH: usize = 3;

/// Year from a nearby folder named like `2015` or `Hà Giang 2015`.
fn date_from_folders(folder: &Path) -> Option<TakenDate> {
    folder
        .ancestors()
        .take(FOLDER_YEAR_DEPTH)
        .filter_map(|f| f.file_name()?.to_str())
        .find_map(|name| {
            let year = YEAR_IN_FOLDER.captures(name)?.get(1)?.as_str().parse::<u32>().ok()?;
            TakenDate::new(year, None, None)
        })
}

pub(crate) fn date_from_unix_seconds(seconds: u64) -> Option<TakenDate> {
    let (year, month, day) = civil_from_unix_seconds(seconds)?;
    TakenDate::new(year, Some(month), Some(day))
}

/// Civil date of a Unix timestamp (UTC), from Howard Hinnant's `civil_from_days`.
fn civil_from_unix_seconds(seconds: u64) -> Option<(u32, u32, u32)> {
    let days = i64::try_from(seconds / 86_400).ok()? + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    Some((
        u32::try_from(year).ok()?,
        u32::try_from(month).ok()?,
        u32::try_from(day).ok()?,
    ))
}
