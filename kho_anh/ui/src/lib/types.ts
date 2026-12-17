// Types mirroring the backend contracts (plans/261217-1339-kho-anh-viewer/api-contract.md and
// plans/261217-1607-kho-anh-iphone-drive/api-contract.md).

export type AssetKind = 'image' | 'video';

export interface AssetSummary {
  id: number;
  kind: AssetKind;
  /** Display width after EXIF orientation; 0 when unknown. */
  width: number;
  /** Display height after EXIF orientation; 0 when unknown. */
  height: number;
  /** Local date-time "YYYY-MM-DDTHH:MM:SS", null = undated. */
  takenAt: string | null;
  durationMs: number | null;
  favorite: boolean;
  broken: boolean;
  offline: boolean;
  livePhotoVideoId: number | null;
}

export interface AssetFilter {
  favorites?: boolean;
  albumId?: number;
  personId?: number;
  trashed?: boolean;
  undated?: boolean;
  kind?: AssetKind;
}

/** key "YYYY-MM" or "undated"; newest first, "undated" last. */
export interface TimelineBucket {
  key: string;
  count: number;
}

export type DateSource = 'exif' | 'fileName' | 'folderName' | 'modificationTime';

export type BackupState = 'none' | 'pending' | 'uploaded' | 'failed';

export interface AssetDetail extends AssetSummary {
  path: string;
  fileName: string;
  size: number;
  modifiedAt: string;
  dateSource: DateSource | null;
  make: string | null;
  model: string | null;
  lens: string | null;
  fNumber: number | null;
  exposureTime: number | null;
  iso: number | null;
  focalLength: number | null;
  latitude: number | null;
  longitude: number | null;
  trashedAt: string | null;
  albums: { id: number; name: string }[];
  people: { id: number; name: string | null; faceId: number }[];
  backupState: BackupState;
}

export interface Album {
  id: number;
  name: string;
  count: number;
  coverId: number | null;
  updatedAt: string;
}

export interface Memory {
  year: number;
  yearsAgo: number;
  assets: AssetSummary[];
}

export interface MapPoint {
  id: number;
  lat: number;
  lon: number;
}

export interface Person {
  id: number;
  name: string | null;
  faceCount: number;
  coverFaceId: number;
  hidden: boolean;
}

export type IndexStage = 'idle' | 'scanning' | 'reading' | 'thumbnails' | 'faces' | 'clip';

export interface IndexStatus {
  roots: string[];
  running: boolean;
  stage: IndexStage;
  done: number;
  total: number;
  assetCount: number;
  lastIndexedAt: string | null;
}

export interface MlStatus {
  modelsReady: boolean;
  downloading: boolean;
  downloadedBytes: number;
  totalBytes: number;
  clipDone: number;
  facesDone: number;
  total: number;
  running: boolean;
  preparing: boolean;
}

export interface EmptyTrashResult {
  moved: number;
  errors: string[];
}

export type MediaKind = 'thumb' | 'preview' | 'original' | 'face';

// ---- iPhone import ----

export interface PhoneDevice {
  id: string;
  name: string;
  locked: boolean;
  /** Unlocked, trusted and its item list has been read. */
  ready: boolean;
  itemCount: number | null;
}

export interface ImportPlan {
  deviceId: string;
  total: number;
  newItems: number;
  newBytes: number;
  alreadyInLibrary: number;
  destination: string;
  freeBytes: number;
}

export type ImportStage = 'idle' | 'listing' | 'copying' | 'verifying' | 'indexing';

export interface ImportStatus {
  running: boolean;
  stage: ImportStage;
  done: number;
  total: number;
  doneBytes: number;
  totalBytes: number;
  errors: string[];
  lastImportId: number | null;
}

export interface ImportRecord {
  id: number;
  deviceName: string;
  startedAt: string;
  fileCount: number;
  bytes: number;
  undone: boolean;
}

export interface UndoImportResult {
  moved: number;
  errors: string[];
}

// ---- Encrypted Google Drive backup ----

export interface BackupConfig {
  enabled: boolean;
  hasKey: boolean;
  /** Signed-in Google e-mail. */
  account: string | null;
  clientIdSet: boolean;
  folderName: string;
  bandwidthLimitKbps: number | null;
  autoBackup: boolean;
}

export type BackupStage = 'idle' | 'encrypting' | 'uploading' | 'verifying' | 'index';

export interface BackupStatus {
  running: boolean;
  stage: BackupStage;
  uploaded: number;
  pending: number;
  failed: number;
  total: number;
  uploadedBytes: number;
  totalBytes: number;
  currentFile: string | null;
  speedBytesPerSec: number;
  lastError: string | null;
  lastBackupAt: string | null;
  driveUsedBytes: number | null;
  driveLimitBytes: number | null;
}

export interface BackupOptions {
  enabled: boolean;
  autoBackup: boolean;
  bandwidthLimitKbps: number | null;
}

export interface RestoreStatus {
  running: boolean;
  done: number;
  total: number;
  doneBytes: number;
  totalBytes: number;
  errors: string[];
}
