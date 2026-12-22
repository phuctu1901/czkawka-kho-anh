//! Backup and restore errors as the user reads them: Vietnamese, short, with the file name for a file's
//! error. The crate keeps English `Display` texts for the log.

use kho_anh_backup::{BackupError, ErrorKind, FileFailure};

use crate::error::KhoError;

/// The reason alone, short, for any kind of error.
pub(crate) const fn kind_message(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::FileNotFound => "không còn thấy tệp (đã bị xoá, chuyển đi, hoặc ổ đĩa bị rút?)",
        ErrorKind::PermissionDenied => "không có quyền đọc hoặc ghi tệp",
        ErrorKind::DiskFull => "ổ đĩa trên máy đã đầy",
        ErrorKind::Io => "lỗi đọc/ghi ổ đĩa",
        ErrorKind::SourceChanged => "tệp bị thay đổi trong lúc đang đọc, sẽ thử lại ở lần sao lưu sau",
        ErrorKind::InvalidRecoveryCode => "mã khôi phục không hợp lệ, hãy kiểm tra lại từng ký tự",
        ErrorKind::KeyMissing => "chưa có khoá mã hoá, hãy tạo khoá hoặc nhập mã khôi phục trước",
        ErrorKind::SecretStore => "không đọc được Keychain của macOS",
        ErrorKind::Encrypt => "không mã hoá được tệp",
        ErrorKind::Decrypt => "không giải mã được (mã khôi phục không phải mã đã dùng khi sao lưu?)",
        ErrorKind::SignInRequired => "chưa đăng nhập Google hoặc phiên đăng nhập đã hết hạn, hãy đăng nhập lại",
        ErrorKind::SignIn => "đăng nhập Google không thành công",
        ErrorKind::Network => "không kết nối được tới Google (mất mạng?)",
        ErrorKind::Http => "Google Drive từ chối yêu cầu",
        ErrorKind::QuotaExceeded => "Google Drive đã hết dung lượng, phần đã tải lên không mất",
        ErrorKind::SessionExpired => "phiên tải lên đã hết hạn, sẽ tải lại ở lần sao lưu sau",
        ErrorKind::ChecksumMismatch => "dữ liệu không khớp khi kiểm tra lại, sẽ thử lại ở lần sau",
        ErrorKind::Protocol => "Google Drive trả lời không như mong đợi",
        ErrorKind::Manifest => "chỉ mục của bản sao lưu bị hỏng",
        ErrorKind::UnsupportedManifestVersion => "bản sao lưu do phiên bản ứng dụng mới hơn tạo, hãy cập nhật ứng dụng",
        ErrorKind::NoRemoteBackup => {
            "không tìm thấy bản sao lưu trên tài khoản Google này (phải dùng đúng OAuth client đã tạo bản sao lưu)"
        }
        ErrorKind::UnsafePath => "đường dẫn trong bản sao lưu không an toàn nên bị bỏ qua",
        ErrorKind::NotInBackup => "tệp chưa có trong bản sao lưu",
        ErrorKind::State => "lỗi cơ sở dữ liệu trạng thái sao lưu",
        ErrorKind::Stopped => "đã dừng",
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// One line for a file that failed: its name, then the reason.
pub(crate) fn file_error(failure: &FileFailure) -> String {
    format!("{}: {}", file_name(&failure.path), kind_message(failure.kind))
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// What the user reads when the backup cannot go on. The English text, which never contains secrets, goes
/// to the log.
#[expect(clippy::needless_pass_by_value, reason = "used as `map_err(backup_error)`")]
pub fn backup_error(error: BackupError) -> KhoError {
    if !matches!(error, BackupError::Stopped) {
        log::warn!("backup: {error}");
    }
    let reason = capitalized(kind_message(error.kind()));
    KhoError::Message(match &error {
        BackupError::SignIn(reason) if reason.contains("timed out") => {
            "Đã chờ 5 phút mà chưa thấy đăng nhập xong trong trình duyệt. Hãy thử lại.".to_string()
        }
        BackupError::Http { status, .. } => format!("{reason} (HTTP {status})"),
        BackupError::UnsupportedManifestVersion { found, supported } => {
            format!("{reason} (phiên bản {found}, ứng dụng này đọc được tới {supported})")
        }
        _ => reason,
    })
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, io};

    use super::*;

    fn io_error(kind: io::ErrorKind) -> BackupError {
        BackupError::io("read \"/library/2024/a.jpg\"")(io::Error::from(kind))
    }

    /// One error of every variant (and of every I/O kind told apart).
    fn every_error() -> Vec<BackupError> {
        vec![
            io_error(io::ErrorKind::NotFound),
            io_error(io::ErrorKind::PermissionDenied),
            io_error(io::ErrorKind::StorageFull),
            io_error(io::ErrorKind::TimedOut),
            BackupError::SourceChanged("/library/2024/a.jpg".into()),
            BackupError::InvalidRecoveryCode,
            BackupError::KeyMissing,
            BackupError::SecretStore("the keychain is locked".to_string()),
            BackupError::Encrypt("write failed".to_string()),
            BackupError::Decrypt("no matching keys found".to_string()),
            BackupError::SignInRequired,
            BackupError::SignIn("access_denied".to_string()),
            BackupError::Network("connection reset by peer".to_string()),
            BackupError::Http {
                status: 403,
                reason: Some("forbidden".to_string()),
                message: "The user does not have sufficient permissions".to_string(),
            },
            BackupError::QuotaExceeded,
            BackupError::SessionExpired,
            BackupError::ChecksumMismatch {
                what: "abc".to_string(),
                expected: "1".to_string(),
                actual: "2".to_string(),
            },
            BackupError::Protocol("missing header".to_string()),
            BackupError::Manifest("expected value at line 1".to_string()),
            BackupError::UnsupportedManifestVersion { found: 9, supported: 1 },
            BackupError::NoRemoteBackup,
            BackupError::UnsafePath("../escape".to_string()),
            BackupError::NotInBackup,
            BackupError::State(rusqlite::Error::InvalidQuery),
            BackupError::Stopped,
        ]
    }

    const ENGLISH: [&str; 14] = [
        " the ",
        "failed",
        "error",
        "cannot",
        "read ",
        "/library",
        "expected",
        "mismatch",
        "denied",
        "network",
        "session",
        "manifest",
        "state database",
        "stopped",
    ];

    fn assert_vietnamese(text: &str) {
        let lower = format!(" {} ", text.to_lowercase());
        for word in ENGLISH {
            assert!(!lower.contains(word), "{text:?} contains {word:?}");
        }
    }

    #[test]
    fn every_error_kind_is_worded_in_vietnamese_with_the_file_name() {
        let errors = every_error();
        let covered: HashSet<ErrorKind> = errors.iter().map(BackupError::kind).collect();
        assert_eq!(covered.len(), ErrorKind::ALL.len(), "a kind has no sample error");
        for error in &errors {
            let line = file_error(&FileFailure::new("2024/Đà Nẵng/IMG_1.HEIC", error));
            assert!(line.starts_with("IMG_1.HEIC: "), "{line}");
            assert!(line.chars().count() < 125, "{line}");
            assert_vietnamese(line.trim_start_matches("IMG_1.HEIC"));
        }
        let messages: HashSet<&str> = ErrorKind::ALL.into_iter().map(kind_message).collect();
        assert_eq!(messages.len(), ErrorKind::ALL.len(), "two kinds share a wording");
        for error in every_error() {
            let text = backup_error(error).to_string();
            assert!(text.chars().next().unwrap().is_uppercase(), "{text}");
            assert_vietnamese(&text);
        }
    }

    #[test]
    fn run_errors_keep_the_details_that_help() {
        let http = BackupError::Http {
            status: 403,
            reason: None,
            message: "forbidden".to_string(),
        };
        assert_eq!(
            backup_error(http).to_string(),
            "Google Drive từ chối yêu cầu (HTTP 403)"
        );
        let waited = BackupError::SignIn("timed out waiting for the browser".to_string());
        assert!(backup_error(waited).to_string().contains("5 phút"));
        assert_eq!(backup_error(BackupError::Stopped).to_string(), "Đã dừng");
        assert_eq!(
            file_error(&FileFailure::new("a.jpg", &BackupError::NotInBackup)),
            "a.jpg: tệp chưa có trong bản sao lưu"
        );
    }
}
