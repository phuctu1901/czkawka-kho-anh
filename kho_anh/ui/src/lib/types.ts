// Types mirroring the backend contracts (plans/261217-1339-kho-anh-viewer/api-contract.md,
// plans/261217-1607-kho-anh-iphone-drive/api-contract.md and plans/261218-0835-kho-anh-cleanup/api-contract.md).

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
  /** Roots that cannot be reached now (drive unplugged). */
  offlineRoots: string[];
  running: boolean;
  stage: IndexStage;
  done: number;
  total: number;
  assetCount: number;
  /** End of the last full scan. */
  lastIndexedAt: string | null;
  /** Roots whose changes are followed live. */
  watching: string[];
  /** Reported paths that are not in the index yet. */
  pendingChanges: number;
  /** Last time the folder watcher changed the index, local `YYYY-MM-DDTHH:MM:SS`. */
  lastChangeAt: string | null;
  catchUp: CatchUp;
}

/** How the watcher learns what changed while it was not watching: system history or a full comparison. */
export type CatchUp = 'none' | 'replay' | 'fullScan';

/** Payload of `library-changed`: asset ids the folder watcher added, changed or removed. */
export interface LibraryChanged {
  added: number[];
  changed: number[];
  removed: number[];
}

export interface ScanSettings {
  /** Days between two full comparisons of the library with the index, 1 to 90. */
  fullScanIntervalDays: number;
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

/** Settings of the Wi-Fi backup server the Immich phone app uploads to. */
export interface WifiSettings {
  enabled: boolean;
  port: number;
  /** `null` = the iPhone import's destination (the first library folder). */
  destination: string | null;
  /** `false` = only this Mac can connect (testing). */
  allInterfaces: boolean;
}

export interface WifiDevice {
  id: string;
  name: string;
  appVersion: string | null;
  /** RFC 3339 UTC. */
  createdAt: string;
  lastSeenAt: string;
  /** The Immich app is open on it right now. */
  online: boolean;
}

export interface WifiLastUpload {
  /** RFC 3339 UTC. */
  at: string;
  fileName: string;
  deviceName: string;
}

/** Uploads of the current run; the counters restart after a quiet while. */
export interface WifiReceiving {
  active: number;
  fileName: string | null;
  receivedBytes: number;
  expectedBytes: number;
  stored: number;
  duplicates: number;
  failed: number;
  /** Stored files are still being added to the library. */
  indexing: boolean;
}

export interface WifiStatus extends WifiSettings {
  running: boolean;
  /** Where uploads go now; `null` while there is no library folder. */
  destinationPath: string | null;
  /** What to type into the phone app, `http://` included; the first is the one to show. */
  addresses: string[];
  ownerEmail: string | null;
  devices: WifiDevice[];
  lastUpload: WifiLastUpload | null;
  receiving: WifiReceiving;
  /** Why the server is not running although it is turned on. */
  error: string | null;
  /** Something to know while it runs (destination unplugged, disk nearly full). */
  notice: string | null;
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

/** What the remote index says is on Drive; all zeros and `null` when the account holds no backup. */
export interface RemoteSummary {
  /** Library files a full restore would write. */
  files: number;
  /** Their size before encryption. */
  bytes: number;
  manifestGeneration: number;
  /** When the stored database snapshot was taken, local `YYYY-MM-DDTHH:MM:SS`. */
  snapshotAt: string | null;
}

// ---- Cleanup tools ----

export type CleanupTool = 'duplicates' | 'similar' | 'broken' | 'organize';
/** Tools started with `cleanup_start`; organize runs through `organize_apply`. */
export type ScanTool = Exclude<CleanupTool, 'organize'>;
export type GroupTool = 'duplicates' | 'similar';
export type Similarity = 'strict' | 'normal' | 'loose';

export interface CleanupStatus {
  running: boolean;
  tool: CleanupTool | null;
  stage: string;
  done: number;
  total: number;
  /** Bytes read from the library drive in stages that read whole files; 0 otherwise. */
  doneBytes: number;
  totalBytes: number;
  /** Assets skipped because their drive is unplugged. */
  skippedOffline: number;
  /** Up to 50 error lines of the last run; `errorCount` is how many there were. */
  errors: string[];
  errorCount: number;
  /** One line for the user when the last run failed or left files out; set when it ends. */
  lastError: string | null;
  /** The last run was stopped before it finished. */
  stopped: boolean;
  finishedAt: Record<CleanupTool, string | null>;
}

export interface GroupAsset extends AssetSummary {
  path: string;
  fileName: string;
  size: number;
  inAlbums: number;
}

export interface DuplicateGroup {
  id: number;
  /** Size of one copy in bytes. */
  size: number;
  assets: GroupAsset[];
  suggestedKeepId: number;
  wastedBytes: number;
}

export type SimilarAsset = GroupAsset & { distance: number };

export interface SimilarGroup {
  id: number;
  assets: SimilarAsset[];
  suggestedKeepId: number;
}

export interface DuplicateGroupsPage {
  total: number;
  wastedBytes: number;
  groups: DuplicateGroup[];
}

export interface SimilarGroupsPage {
  total: number;
  groups: SimilarGroup[];
}

export type GoodCopyMatch = 'nameAndSize' | 'name' | 'size';

export interface GoodCopy {
  /** `null` when the good copy is a file outside the index. */
  assetId: number | null;
  path: string;
  matchedBy: GoodCopyMatch;
  reliable: boolean;
}

export interface BrokenItem {
  asset: GroupAsset;
  error: string;
  goodCopy: GoodCopy | null;
}

export interface BrokenItemsPage {
  total: number;
  withGoodCopy: number;
  items: BrokenItem[];
}

export type BrokenFilter = 'withGoodCopy' | 'withoutGoodCopy';

export type OrganizeLayout = 'year' | 'yearMonth' | 'yearMonthDay';

export interface OrganizeOptions {
  layout: OrganizeLayout;
  /** `null` = the first library root. */
  root: string | null;
  undatedFolder: string;
  includeVideos: boolean;
}

export interface OrganizeItem {
  id: number;
  from: string;
  to: string;
  dateSource: string | null;
}

export interface OrganizePlan {
  toMove: number;
  alreadyInPlace: number;
  undated: number;
  conflictsRenamed: number;
  bytes: number;
  /** Files left where they are because an identical file already has their target name. */
  identicalSkipped: number;
}

/** The plan last previewed and not applied, recomputed from the index as it is now. */
export interface OrganizeLastPlan {
  options: OrganizeOptions;
  plan: OrganizePlan;
}

export interface OrganizeRecord {
  id: number;
  startedAt: string;
  moved: number;
  undone: boolean;
  root: string;
}

export interface OrganizeUndoResult {
  moved: number;
  errors: string[];
}
