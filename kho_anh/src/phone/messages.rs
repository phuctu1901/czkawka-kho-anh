//! What the UI gets from an import: the crate's status and reports with every error worded in Vietnamese.
//! The crate keeps English `Display` texts for the log.

use kho_anh_iphone::{Failure, FailureKind, ImportStage, PhoneError, UndoReport};
use serde::Serialize;

use crate::error::KhoError;

/// `ImportStatus` of the API contract.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportStatus {
    pub running: bool,
    pub stage: ImportStage,
    pub done: usize,
    pub total: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub errors: Vec<String>,
    pub last_import_id: Option<u64>,
}

impl From<&kho_anh_iphone::ImportStatus> for ImportStatus {
    fn from(status: &kho_anh_iphone::ImportStatus) -> Self {
        Self {
            running: status.running,
            stage: status.stage,
            done: status.done,
            total: status.total,
            done_bytes: status.done_bytes,
            total_bytes: status.total_bytes,
            errors: status.errors.iter().map(failure_message).collect(),
            last_import_id: status.last_import_id,
        }
    }
}

/// `{ moved, errors }` of `undo_import`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UndoResult {
    pub moved: usize,
    pub errors: Vec<String>,
}

impl From<&UndoReport> for UndoResult {
    fn from(report: &UndoReport) -> Self {
        Self {
            moved: report.moved,
            errors: report.errors.iter().map(failure_message).collect(),
        }
    }
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// The reason alone, short, for any kind of failure.
pub(crate) const fn kind_message(kind: FailureKind) -> &'static str {
    match kind {
        FailureKind::Unsupported => "chỉ nhập được ảnh từ iPhone trên macOS",
        FailureKind::AlreadyRunning => "trình theo dõi iPhone đã chạy sẵn",
        FailureKind::CalledOnMainThread => "lỗi nội bộ của ứng dụng (gọi sai luồng)",
        FailureKind::DeviceNotFound => "iPhone không còn kết nối, hãy cắm lại cáp rồi thử lại",
        FailureKind::Locked => "iPhone đang khoá hoặc chưa tin cậy máy tính này, hãy mở khoá và chọn \"Tin cậy\"",
        FailureKind::Session => "mất phiên làm việc với iPhone, hãy rút cáp, cắm lại rồi thử lại",
        FailureKind::Timeout => "iPhone không phản hồi",
        FailureKind::ItemNotFound => "tệp không còn trên iPhone",
        FailureKind::Download => "không tải được từ iPhone",
        FailureKind::SizeMismatch => "tải về không đủ dung lượng, sẽ nhập lại ở lần sau",
        FailureKind::CopyMismatch => "bản chép vào thư viện khác với bản tải về, sẽ nhập lại ở lần sau",
        FailureKind::Cancelled => "đã huỷ",
        FailureKind::InsufficientSpace => "không đủ dung lượng trống ở thư mục đích",
        FailureKind::FileNotFound => "không còn thấy tệp hoặc thư mục (ổ đĩa bị rút?)",
        FailureKind::PermissionDenied => "không có quyền ghi vào thư mục đích",
        FailureKind::DiskFull => "ổ đĩa đích đã đầy",
        FailureKind::Io => "lỗi đọc/ghi ổ đĩa",
        FailureKind::Journal => "nhật ký nhập ảnh bị hỏng",
        FailureKind::ImportNotFound => "không tìm thấy lần nhập này, hoặc đã hoàn tác rồi",
        FailureKind::CreateFolder => "không tạo được thư mục trong thư viện",
        FailureKind::NoFreeName => "không còn tên trống trong thư mục đích",
        FailureKind::Place => "không chuyển được tệp vào thư viện",
        FailureKind::ChangedAfterImport => "tệp đã bị sửa sau khi nhập nên được giữ nguyên",
        FailureKind::Remove => "không chuyển được tệp vào Thùng rác",
    }
}

/// One line for the list of errors: the file name when there is one, then the reason.
pub(crate) fn failure_message(failure: &Failure) -> String {
    let reason = kind_message(failure.kind);
    if let Some(file) = &failure.file {
        return format!("{file}: {reason}");
    }
    let mut chars = reason.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// What the user reads when the phone or the destination stops an import. The English text goes to the log.
#[expect(clippy::needless_pass_by_value, reason = "used as `map_err(phone_error)`")]
pub(crate) fn phone_error(error: PhoneError) -> KhoError {
    log::warn!("iPhone import: {error}");
    KhoError::Message(match &error {
        PhoneError::Timeout(seconds) => format!("iPhone không phản hồi sau {seconds} giây"),
        PhoneError::InsufficientSpace { needed, free, .. } => format!(
            "Không đủ dung lượng trống ở thư mục đích: cần {}, còn {}",
            gigabytes(*needed),
            gigabytes(*free)
        ),
        PhoneError::Cancelled => "Đã huỷ".to_string(),
        other => failure_message(&Failure::new(None, other)),
    })
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, io, path::PathBuf};

    use super::*;

    fn io_error() -> io::Error {
        io::Error::from(io::ErrorKind::PermissionDenied)
    }

    /// One error of every variant, so a new variant without a wording fails to compile in `kind_message`
    /// and a new kind without a sample fails here.
    fn every_error() -> Vec<PhoneError> {
        vec![
            PhoneError::Unsupported,
            PhoneError::AlreadyRunning,
            PhoneError::CalledOnMainThread,
            PhoneError::DeviceNotFound("device-1".to_string()),
            PhoneError::Locked,
            PhoneError::Session("the device closed the session".to_string()),
            PhoneError::Timeout(30),
            PhoneError::ItemNotFound("IMG_1.HEIC".to_string()),
            PhoneError::Download {
                name: "IMG_1.HEIC".to_string(),
                message: "the device refused".to_string(),
            },
            PhoneError::SizeMismatch {
                name: "IMG_1.HEIC".to_string(),
                expected: 20,
                received: 17,
            },
            PhoneError::CopyMismatch {
                name: "IMG_1.HEIC".to_string(),
            },
            PhoneError::Cancelled,
            PhoneError::InsufficientSpace {
                destination: PathBuf::from("/library"),
                needed: 3_000_000_000,
                free: 1_000_000_000,
            },
            PhoneError::Io {
                path: PathBuf::from("/library/x"),
                source: io::Error::other("odd"),
            },
            PhoneError::Io {
                path: PathBuf::from("/library/x"),
                source: io::Error::from(io::ErrorKind::NotFound),
            },
            PhoneError::Io {
                path: PathBuf::from("/library/x"),
                source: io_error(),
            },
            PhoneError::Io {
                path: PathBuf::from("/library/x"),
                source: io::Error::from(io::ErrorKind::StorageFull),
            },
            PhoneError::Journal {
                path: PathBuf::from("/library/.kho-anh-import/1.jsonl"),
                message: "line 3: expected value".to_string(),
            },
            PhoneError::ImportNotFound(7),
            PhoneError::CreateFolder {
                path: PathBuf::from("/library/2024/05"),
                source: io::Error::other("odd"),
            },
            PhoneError::NoFreeName(PathBuf::from("/library/2024/05")),
            PhoneError::Place {
                target: PathBuf::from("/library/2024/05/IMG_1.HEIC"),
                source: io::Error::other("odd"),
            },
            PhoneError::ChangedAfterImport(PathBuf::from("/library/2024/05/IMG_1.HEIC")),
            PhoneError::Remove {
                path: PathBuf::from("/library/2024/05/IMG_1.HEIC"),
                source: io::Error::other("odd"),
            },
        ]
    }

    /// English words the crate's own texts are made of; none may reach the user.
    const ENGLISH: [&str; 12] = [
        " the ", "failed", "error", "cannot", "device", "download", "journal", "bytes", "denied", "odd", "line 3",
        "/library",
    ];

    fn assert_vietnamese(text: &str) {
        let lower = format!(" {} ", text.to_lowercase());
        for word in ENGLISH {
            assert!(!lower.contains(word), "{text:?} contains {word:?}");
        }
    }

    #[test]
    fn every_failure_kind_is_worded_in_vietnamese_with_the_file_name() {
        let errors = every_error();
        let covered: HashSet<FailureKind> = errors.iter().map(PhoneError::kind).collect();
        assert_eq!(covered.len(), FailureKind::ALL.len(), "a kind has no sample error");
        for error in &errors {
            let per_file = failure_message(&Failure::new(Some("IMG_1.HEIC"), error));
            assert!(per_file.starts_with("IMG_1.HEIC: "), "{per_file}");
            assert!(per_file.chars().count() < 110, "{per_file}");
            assert_vietnamese(per_file.trim_start_matches("IMG_1.HEIC"));
            let whole_run = failure_message(&Failure::new(None, error));
            assert!(whole_run.chars().next().unwrap().is_uppercase(), "{whole_run}");
            assert_vietnamese(&whole_run);
        }
        let messages: HashSet<&str> = FailureKind::ALL.into_iter().map(kind_message).collect();
        assert_eq!(messages.len(), FailureKind::ALL.len(), "two kinds share a wording");
    }

    #[test]
    fn run_errors_keep_their_numbers_and_views_translate_every_entry() {
        for error in every_error() {
            assert_vietnamese(&phone_error(error).to_string());
        }
        assert_eq!(
            phone_error(PhoneError::Timeout(30)).to_string(),
            "iPhone không phản hồi sau 30 giây"
        );
        let space = phone_error(PhoneError::InsufficientSpace {
            destination: PathBuf::from("/library"),
            needed: 3_000_000_000,
            free: 1_000_000_000,
        });
        assert_eq!(
            space.to_string(),
            "Không đủ dung lượng trống ở thư mục đích: cần 3.0 GB, còn 1.0 GB"
        );

        let denied = PhoneError::Place {
            target: PathBuf::from("/library/2024/05/IMG_2.HEIC"),
            source: io_error(),
        };
        let crate_status = kho_anh_iphone::ImportStatus {
            done: 2,
            total: 2,
            errors: vec![
                Failure::new(Some("IMG_2.HEIC"), &denied),
                Failure::new(None, &PhoneError::Locked),
            ],
            ..kho_anh_iphone::ImportStatus::default()
        };
        let status = ImportStatus::from(&crate_status);
        assert_eq!((status.done, status.total), (2, 2));
        assert_eq!(status.errors[0], "IMG_2.HEIC: không có quyền ghi vào thư mục đích");
        assert!(status.errors[1].starts_with("IPhone đang khoá") || status.errors[1].starts_with("iPhone"));
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["doneBytes"], 0);
        assert!(json["errors"][0].is_string() && json["lastImportId"].is_null());

        let report = UndoReport {
            moved: 1,
            errors: vec![Failure::new(
                Some("IMG_3.HEIC"),
                &PhoneError::ChangedAfterImport(PathBuf::from("/library/2024/05/IMG_3.HEIC")),
            )],
            removed: Vec::new(),
        };
        let result = UndoResult::from(&report);
        assert_eq!(result.moved, 1);
        assert_eq!(
            result.errors,
            ["IMG_3.HEIC: tệp đã bị sửa sau khi nhập nên được giữ nguyên"]
        );
    }
}
