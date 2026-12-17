//! When a photo was taken, as local wall-clock text `YYYY-MM-DDTHH:MM:SS`.
//! Same order as the photo organizer of `czkawka_core` (EXIF, file name, folder year), whose helpers are crate
//! private and only resolve to the day; here the time of day is kept for timeline ordering.

use std::{path::Path, sync::LazyLock};

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use regex::Regex;

use crate::{media::CreationDate, model::DateSource};

const OUTPUT_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";
/// Camera clocks never set write 0000 or the 1904/1970 epochs; scanned prints may legitimately be older than 1990.
const MIN_METADATA_YEAR: i32 = 1971;
/// Names and folders are guesses; old years there are more often numbers than dates.
const MIN_GUESSED_YEAR: i32 = 1990;
/// Folders above this depth describe the disk layout rather than the photos.
const FOLDER_YEAR_DEPTH: usize = 3;

/// `IMG_20160209_161249`, `photo_2023-05-12_10-11-12`, `IMG-20190101-WA0001`, `Screenshot 2019.01.02`.
static DATE_IN_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:^|[^0-9])((?:19|20)\d{2})[-_.]?(0[1-9]|1[0-2])[-_.]?(0[1-9]|[12]\d|3[01])(?:[-_. T]?([01]\d|2[0-3])[-_.:]?([0-5]\d)[-_.:]?([0-5]\d))?(?:[^0-9]|$)",
    )
    .expect("valid regex")
});
/// Milliseconds since 1970 used as a name by many Android apps (`1639471234567.jpg`).
static MILLIS_IN_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^0-9])(1[2-9]\d{11})(?:[^0-9]|$)").expect("valid regex"));
static YEAR_IN_FOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^0-9])((?:19|20)\d{2})(?:[^0-9]|$)").expect("valid regex"));

fn max_year() -> i32 {
    Local::now().year() + 1
}

fn format(date_time: NaiveDateTime) -> String {
    date_time.format(OUTPUT_FORMAT).to_string()
}

fn build(numbers: &[u32], min_year: i32) -> Option<NaiveDateTime> {
    let [year, month, day, rest @ ..] = numbers else {
        return None;
    };
    let year = i32::try_from(*year)
        .ok()
        .filter(|y| (min_year..=max_year()).contains(y))?;
    let date = NaiveDate::from_ymd_opt(year, *month, *day)?;
    let time = match rest {
        [hour, minute, second, ..] => NaiveTime::from_hms_opt(*hour, *minute, (*second).min(59))?,
        _ => NaiveTime::MIN,
    };
    Some(date.and_time(time))
}

/// EXIF `DateTimeOriginal` (`2023:05:01 10:11:12`), kept as the camera's wall-clock time.
pub fn from_exif_text(text: &str) -> Option<String> {
    let numbers: Vec<u32> = text
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .take(6)
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    build(&numbers, MIN_METADATA_YEAR).map(format)
}

/// Video container dates: local text with an offset stays as written, UTC (`Z`) and absolute times become local.
pub fn from_creation_date(created: &CreationDate) -> Option<String> {
    match created {
        CreationDate::Text(text) if text.trim_end().ends_with('Z') => {
            let utc = DateTime::parse_from_rfc3339(text.trim()).ok()?.with_timezone(&Utc);
            let local = utc.with_timezone(&Local).naive_local();
            (local.year() >= MIN_METADATA_YEAR).then(|| format(local))
        }
        CreationDate::Text(text) => from_exif_text(text),
        CreationDate::UnixSeconds(seconds) => {
            let utc = DateTime::from_timestamp(seconds.floor() as i64, 0)?;
            let local = utc.with_timezone(&Local).naive_local();
            (local.year() >= MIN_METADATA_YEAR && local.year() <= max_year()).then(|| format(local))
        }
    }
}

pub fn from_file_name(name: &str) -> Option<String> {
    if let Some(caps) = DATE_IN_NAME.captures(name) {
        let numbers: Vec<u32> = (1..=6)
            .map_while(|i| caps.get(i).and_then(|m| m.as_str().parse().ok()))
            .collect();
        return build(&numbers, MIN_GUESSED_YEAR).map(format);
    }
    let millis: i64 = MILLIS_IN_NAME.captures(name)?.get(1)?.as_str().parse().ok()?;
    let local = Local.timestamp_millis_opt(millis).single()?.naive_local();
    (MIN_GUESSED_YEAR..=max_year())
        .contains(&local.year())
        .then(|| format(local))
}

/// Year of the nearest folder named like `2015` or `Hà Giang 2015`, looking at most three levels up
/// from the file but never above the library root.
pub fn year_from_folders(relative_folder: &Path) -> Option<i32> {
    relative_folder
        .ancestors()
        .take(FOLDER_YEAR_DEPTH)
        .filter_map(|folder| folder.file_name()?.to_str())
        .find_map(|name| {
            let year: i32 = YEAR_IN_FOLDER.captures(name)?.get(1)?.as_str().parse().ok()?;
            (MIN_GUESSED_YEAR..=max_year()).contains(&year).then_some(year)
        })
}

/// Picks the best date. A folder year alone is placed on January 1st; when the file was last modified in that
/// same year the modification time is the closer guess. Files with nothing to go on stay undated.
pub fn resolve(
    metadata_date: Option<String>,
    file_name: &str,
    relative_folder: &Path,
    mtime_nanos: i64,
) -> Option<(String, DateSource)> {
    if let Some(date) = metadata_date {
        return Some((date, DateSource::Exif));
    }
    if let Some(date) = from_file_name(file_name) {
        return Some((date, DateSource::FileName));
    }
    let year = year_from_folders(relative_folder)?;
    let modified = DateTime::from_timestamp_nanos(mtime_nanos)
        .with_timezone(&Local)
        .naive_local();
    if modified.year() == year {
        return Some((format(modified), DateSource::ModificationTime));
    }
    let new_year = NaiveDate::from_ymd_opt(year, 1, 1)?.and_time(NaiveTime::MIN);
    Some((format(new_year), DateSource::FolderName))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_dates() {
        assert_eq!(
            from_exif_text("2023:05:01 10:11:12").as_deref(),
            Some("2023-05-01T10:11:12")
        );
        assert_eq!(
            from_exif_text("2023:05:01 10:11:12\0").as_deref(),
            Some("2023-05-01T10:11:12")
        );
        assert_eq!(
            from_exif_text("2016-02-09T16:12:49+07:00").as_deref(),
            Some("2016-02-09T16:12:49")
        );
        assert_eq!(from_exif_text("0000:00:00 00:00:00"), None);
        assert_eq!(from_exif_text("2023:13:01 10:11:12"), None);
        assert_eq!(from_exif_text("1904:01:01 00:00:00"), None);
    }

    #[test]
    fn file_name_dates() {
        assert_eq!(
            from_file_name("IMG_20160209_161249.jpg").as_deref(),
            Some("2016-02-09T16:12:49")
        );
        assert_eq!(
            from_file_name("photo_2023-05-12_10-11-12.jpg").as_deref(),
            Some("2023-05-12T10:11:12")
        );
        assert_eq!(
            from_file_name("IMG-20190101-WA0001.jpg").as_deref(),
            Some("2019-01-01T00:00:00")
        );
        assert_eq!(
            from_file_name("Screenshot 2019.01.02 at 10.11.12.png").as_deref(),
            Some("2019-01-02T00:00:00")
        );
        assert_eq!(from_file_name("IMG_1234.HEIC"), None);
        assert!(from_file_name("1639471234567.jpg").is_some_and(|d| d.starts_with("2021-12-14")));
    }

    #[test]
    fn folder_years_stop_at_three_levels() {
        assert_eq!(year_from_folders(Path::new("Hà Giang 2015/day 1")), Some(2015));
        assert_eq!(year_from_folders(Path::new("2015/a/b/c")), None);
        assert_eq!(year_from_folders(Path::new("misc")), None);
    }

    #[test]
    fn resolve_order() {
        let mtime_2015 = Local
            .with_ymd_and_hms(2015, 7, 3, 8, 0, 0)
            .unwrap()
            .timestamp_nanos_opt()
            .unwrap();
        let mtime_2020 = Local
            .with_ymd_and_hms(2020, 1, 1, 0, 0, 0)
            .unwrap()
            .timestamp_nanos_opt()
            .unwrap();
        let folder = Path::new("2015");
        assert_eq!(
            resolve(Some("2010-01-01T00:00:00".into()), "IMG_20160209_161249.jpg", folder, 0),
            Some(("2010-01-01T00:00:00".into(), DateSource::Exif))
        );
        assert_eq!(
            resolve(None, "IMG_20160209_161249.jpg", folder, 0),
            Some(("2016-02-09T16:12:49".into(), DateSource::FileName))
        );
        assert_eq!(
            resolve(None, "a.jpg", folder, mtime_2015),
            Some(("2015-07-03T08:00:00".into(), DateSource::ModificationTime))
        );
        assert_eq!(
            resolve(None, "a.jpg", folder, mtime_2020),
            Some(("2015-01-01T00:00:00".into(), DateSource::FolderName))
        );
        assert_eq!(resolve(None, "a.jpg", Path::new("misc"), mtime_2020), None);
    }

    #[test]
    fn video_dates() {
        assert_eq!(
            from_creation_date(&CreationDate::Text("2023-05-01T10:11:12+0700".into())).as_deref(),
            Some("2023-05-01T10:11:12")
        );
        let utc = from_creation_date(&CreationDate::Text("2023-05-01T03:11:12.000000Z".into())).unwrap();
        let expected = Utc
            .with_ymd_and_hms(2023, 5, 1, 3, 11, 12)
            .unwrap()
            .with_timezone(&Local)
            .format(OUTPUT_FORMAT)
            .to_string();
        assert_eq!(utc, expected);
        assert_eq!(from_creation_date(&CreationDate::UnixSeconds(-2_082_844_800.0)), None);
    }
}
