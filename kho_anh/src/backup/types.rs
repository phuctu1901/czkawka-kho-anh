//! Backup types shared with the frontend, see the API contract.

use kho_anh_backup::{BackupError, BackupStage, FileStatus};
use serde::Serialize;

use crate::error::KhoError;

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackupConfig {
    pub enabled: bool,
    pub has_key: bool,
    pub account: Option<String>,
    pub client_id_set: bool,
    pub folder_name: String,
    pub bandwidth_limit_kbps: Option<u64>,
    pub auto_backup: bool,
}

#[derive(Serialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    #[default]
    Idle,
    Encrypting,
    Uploading,
    Verifying,
    Index,
}

impl From<BackupStage> for Stage {
    fn from(stage: BackupStage) -> Self {
        match stage {
            BackupStage::Encrypting => Self::Encrypting,
            BackupStage::Uploading => Self::Uploading,
            BackupStage::Verifying => Self::Verifying,
            BackupStage::Index => Self::Index,
        }
    }
}

#[derive(Serialize, Clone, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackupStatus {
    pub running: bool,
    pub stage: Stage,
    pub uploaded: u64,
    pub pending: u64,
    pub failed: u64,
    pub total: u64,
    pub uploaded_bytes: u64,
    pub total_bytes: u64,
    pub current_file: Option<String>,
    pub speed_bytes_per_sec: u64,
    pub last_error: Option<String>,
    /// Local wall-clock time, `YYYY-MM-DDTHH:MM:SS`.
    pub last_backup_at: Option<String>,
    pub drive_used_bytes: Option<u64>,
    pub drive_limit_bytes: Option<u64>,
}

#[derive(Serialize, Clone, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RestoreStatus {
    pub running: bool,
    pub done: u64,
    pub total: u64,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub errors: Vec<String>,
}

/// What the remote index says is on Drive.
#[derive(Serialize, Clone, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSummary {
    /// Library files a full restore would write.
    pub files: u64,
    /// Their size, before encryption.
    pub bytes: u64,
    /// 0 when the account holds no backup.
    pub manifest_generation: u64,
    /// When the stored database snapshot was taken, local wall-clock time `YYYY-MM-DDTHH:MM:SS`.
    pub snapshot_at: Option<String>,
}

/// `AssetDetail.backupState`.
#[derive(Serialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum BackupState {
    /// Backup is not set up, or this file is not part of it (trashed, drive unplugged).
    #[default]
    None,
    Pending,
    Uploaded,
    Failed,
}

impl From<FileStatus> for BackupState {
    fn from(status: FileStatus) -> Self {
        match status {
            FileStatus::Pending | FileStatus::Uploading => Self::Pending,
            FileStatus::Uploaded => Self::Uploaded,
            FileStatus::Failed => Self::Failed,
        }
    }
}

/// What the user reads when the backup cannot go on. The crate's messages never contain secrets.
pub fn backup_error(error: BackupError) -> KhoError {
    KhoError::Message(match error {
        BackupError::SignInRequired => {
            "Chưa đăng nhập Google hoặc phiên đăng nhập đã hết hạn. Hãy đăng nhập lại.".to_string()
        }
        BackupError::SignIn(reason) if reason.contains("timed out") => {
            "Đã chờ 5 phút mà chưa thấy đăng nhập xong trong trình duyệt. Hãy thử lại.".to_string()
        }
        BackupError::SignIn(reason) => format!("Đăng nhập Google không thành công: {reason}"),
        BackupError::Network(reason) => format!("Không kết nối được tới Google (mất mạng?): {reason}"),
        BackupError::QuotaExceeded => {
            "Google Drive đã hết dung lượng. Hãy mua thêm dung lượng rồi chạy lại; phần đã tải lên không mất."
                .to_string()
        }
        BackupError::InvalidRecoveryCode => "Mã khôi phục không hợp lệ. Hãy kiểm tra lại từng ký tự.".to_string(),
        BackupError::KeyMissing => "Chưa có khoá mã hoá. Hãy tạo khoá hoặc nhập mã khôi phục trước.".to_string(),
        BackupError::NoRemoteBackup => "Không tìm thấy bản sao lưu trên tài khoản Google này. Phải dùng đúng OAuth \
                                        client (cùng dự án Google Cloud) đã tạo bản sao lưu."
            .to_string(),
        BackupError::Decrypt(reason) => {
            format!("Không giải mã được bản sao lưu (mã khôi phục không phải mã đã dùng khi sao lưu?): {reason}")
        }
        BackupError::Stopped => "Đã dừng".to_string(),
        other => format!("Lỗi sao lưu: {other}"),
    })
}
