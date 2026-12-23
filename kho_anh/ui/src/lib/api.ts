// Typed wrapper around the Tauri backend commands, events and the `kho://` media protocol.
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  Album,
  AssetDetail,
  AssetFilter,
  AssetSummary,
  BackupConfig,
  BackupOptions,
  BackupStatus,
  BrokenFilter,
  BrokenItemsPage,
  CleanupStatus,
  DuplicateGroupsPage,
  EmptyTrashResult,
  GroupTool,
  ImportPlan,
  ImportRecord,
  ImportStatus,
  IndexStatus,
  LibraryChanged,
  MapPoint,
  MediaKind,
  Memory,
  MlStatus,
  OrganizeItem,
  OrganizeLastPlan,
  OrganizeOptions,
  OrganizePlan,
  OrganizeRecord,
  OrganizeUndoResult,
  Person,
  PhoneDevice,
  RemoteSummary,
  RestoreStatus,
  ScanSettings,
  ScanTool,
  Similarity,
  SimilarGroupsPage,
  TimelineBucket,
  UndoImportResult,
  WifiSettings,
  WifiStatus,
} from './types';

export const api = {
  getRoots: () => invoke<string[]>('get_roots'),
  setRoots: (roots: string[]) => invoke<void>('set_roots', { roots }),
  startIndex: () => invoke<void>('start_index'),
  indexStatus: () => invoke<IndexStatus>('index_status'),
  scanSettings: () => invoke<ScanSettings>('scan_settings'),
  setScanSettings: (settings: ScanSettings) => invoke<void>('set_scan_settings', { settings }),

  timelineBuckets: (filter: AssetFilter) => invoke<TimelineBucket[]>('timeline_buckets', { filter }),
  bucketAssets: (key: string, filter: AssetFilter) =>
    invoke<AssetSummary[]>('bucket_assets', { key, filter }),
  assetDetail: (id: number) => invoke<AssetDetail>('asset_detail', { id }),

  setFavorite: (ids: number[], favorite: boolean) => invoke<void>('set_favorite', { ids, favorite }),
  trashAssets: (ids: number[]) => invoke<void>('trash_assets', { ids }),
  restoreAssets: (ids: number[]) => invoke<void>('restore_assets', { ids }),
  /** `null` empties the whole trash. Files go to the macOS Trash. */
  emptyTrash: (ids: number[] | null) => invoke<EmptyTrashResult>('empty_trash', { ids }),

  listAlbums: () => invoke<Album[]>('list_albums'),
  createAlbum: (name: string, ids: number[]) => invoke<Album>('create_album', { name, ids }),
  renameAlbum: (id: number, name: string) => invoke<void>('rename_album', { id, name }),
  deleteAlbum: (id: number) => invoke<void>('delete_album', { id }),
  addToAlbum: (albumId: number, ids: number[]) => invoke<void>('add_to_album', { albumId, ids }),
  removeFromAlbum: (albumId: number, ids: number[]) =>
    invoke<void>('remove_from_album', { albumId, ids }),

  memories: (today: string) => invoke<Memory[]>('memories', { today }),
  mapPoints: (filter: AssetFilter) => invoke<MapPoint[]>('map_points', { filter }),
  searchAssets: (query: string, limit: number) =>
    invoke<AssetSummary[]>('search_assets', { query, limit }),

  listPeople: (includeHidden: boolean) => invoke<Person[]>('list_people', { includeHidden }),
  renamePerson: (id: number, name: string) => invoke<void>('rename_person', { id, name }),
  mergePeople: (targetId: number, sourceIds: number[]) =>
    invoke<void>('merge_people', { targetId, sourceIds }),
  setPersonHidden: (id: number, hidden: boolean) =>
    invoke<void>('set_person_hidden', { id, hidden }),

  mlStatus: () => invoke<MlStatus>('ml_status'),
  startMl: () => invoke<void>('start_ml'),
  revealInFinder: (id: number) => invoke<void>('reveal_in_finder', { id }),

  phoneDevices: () => invoke<PhoneDevice[]>('phone_devices'),
  /** `destination: null` = the first library root. */
  phonePlanImport: (deviceId: string, destination: string | null) =>
    invoke<ImportPlan>('phone_plan_import', { deviceId, destination }),
  phoneStartImport: (deviceId: string, destination: string | null) =>
    invoke<void>('phone_start_import', { deviceId, destination }),
  phoneCancelImport: () => invoke<void>('phone_cancel_import'),
  importStatus: () => invoke<ImportStatus>('import_status'),
  importHistory: () => invoke<ImportRecord[]>('import_history'),
  /** Moves that import's files to the macOS Trash and removes them from the index. */
  undoImport: (id: number) => invoke<UndoImportResult>('undo_import', { id }),

  wifiStatus: () => invoke<WifiStatus>('wifi_status'),
  /** Restarts the server; a port that cannot be opened comes back as `status.error`, not as a rejection. */
  wifiSetSettings: (settings: WifiSettings) => invoke<WifiStatus>('wifi_set_settings', { settings }),
  /** Creates or changes the account the phone signs in with. The password is never returned. */
  wifiSetOwner: (email: string, password: string) => invoke<WifiStatus>('wifi_set_owner', { email, password }),
  wifiRevokeDevice: (id: string) => invoke<WifiStatus>('wifi_revoke_device', { id }),
  wifiRevokeAll: () => invoke<WifiStatus>('wifi_revoke_all'),

  backupConfig: () => invoke<BackupConfig>('backup_config'),
  backupSetClient: (clientId: string, clientSecret: string) =>
    invoke<void>('backup_set_client', { clientId, clientSecret }),
  /** Opens the browser; resolves with the account e-mail once the user has signed in. */
  backupSignIn: () => invoke<string>('backup_sign_in'),
  backupSignOut: () => invoke<void>('backup_sign_out'),
  /** Resolves with the recovery code, which the backend returns only this once. */
  backupCreateKey: () => invoke<string>('backup_create_key'),
  backupImportKey: (recoveryCode: string) => invoke<void>('backup_import_key', { recoveryCode }),
  backupSetOptions: (o: BackupOptions) => invoke<void>('backup_set_options', { ...o }),
  backupStart: () => invoke<void>('backup_start'),
  backupStop: () => invoke<void>('backup_stop'),
  backupStatus: () => invoke<BackupStatus>('backup_status'),
  /** `ids: null` = everything in the remote index. */
  restoreStart: (target: string, ids: number[] | null) => invoke<void>('restore_start', { target, ids }),
  restoreStatus: () => invoke<RestoreStatus>('restore_status'),
  restoreStop: () => invoke<void>('restore_stop'),
  /** Asks Google what the backup holds; can take a few seconds. */
  backupRemoteSummary: () => invoke<RemoteSummary>('backup_remote_summary'),
  /** Writes the backed-up database as a new file into the folder `target`; resolves with the file's path. */
  restoreLibrarySnapshot: (target: string) => invoke<string>('restore_library_snapshot', { target }),

  /** Scans the index; progress arrives as `cleanup-status`. `similarity` only applies to `similar`. */
  cleanupStart: (tool: ScanTool, options?: { similarity?: Similarity }) =>
    invoke<void>('cleanup_start', { tool, options }),
  cleanupStop: () => invoke<void>('cleanup_stop'),
  cleanupStatus: () => invoke<CleanupStatus>('cleanup_status'),
  /** Biggest waste first. */
  duplicateGroups: (offset: number, limit: number) =>
    invoke<DuplicateGroupsPage>('duplicate_groups', { offset, limit }),
  similarGroups: (offset: number, limit: number) =>
    invoke<SimilarGroupsPage>('similar_groups', { offset, limit }),
  /** `total` and `withGoodCopy` count every broken photo whatever the `filter`. */
  brokenItems: (offset: number, limit: number, filter?: BrokenFilter) =>
    invoke<BrokenItemsPage>('broken_items', { offset, limit, filter }),
  /** Ids of every asset except the suggested keep in each group. */
  /** Extras of every group; for `broken`, the broken photos that have a reliable good copy. */
  cleanupSelectExtras: (tool: ScanTool) => invoke<number[]>('cleanup_select_extras', { tool }),
  /** Hides a group for good, also when a later scan finds the same photos together again. */
  cleanupIgnoreGroup: (tool: GroupTool, groupId: number) =>
    invoke<void>('cleanup_ignore_group', { tool, groupId }),
  /** Every group the user dismissed, in the shape of that tool's list (not paged). */
  cleanupIgnoredGroups: <T extends GroupTool>(tool: T) =>
    invoke<T extends 'duplicates' ? DuplicateGroupsPage : SimilarGroupsPage>('cleanup_ignored_groups', { tool }),
  /** The group shows up in the normal list again. */
  cleanupUnignoreGroup: (tool: GroupTool, groupId: number) =>
    invoke<void>('cleanup_unignore_group', { tool, groupId }),
  /** App trash, refused when a duplicate or similar group would lose all its photos. */
  cleanupTrash: (tool: ScanTool, ids: number[]) => invoke<void>('cleanup_trash', { tool, ids }),
  /** Computed from the index; touches no file. */
  organizePlan: (options: OrganizeOptions) => invoke<OrganizePlan>('organize_plan', { options }),
  /** `null` when there is none or its library folder is offline. Also makes it the plan `organizeApply` runs. */
  organizeLastPlan: () => invoke<OrganizeLastPlan | null>('organize_last_plan'),
  organizePlanItems: (offset: number, limit: number) =>
    invoke<OrganizeItem[]>('organize_plan_items', { offset, limit }),
  /** Applies the last plan; progress arrives as `cleanup-status` with tool `organize`. */
  organizeApply: () => invoke<void>('organize_apply'),
  organizeHistory: () => invoke<OrganizeRecord[]>('organize_history'),
  organizeUndo: (id: number) => invoke<OrganizeUndoResult>('organize_undo', { id }),
};

export const events = {
  onIndexStatus: (cb: (s: IndexStatus) => void): Promise<UnlistenFn> =>
    listen<IndexStatus>('index-status', (e) => cb(e.payload)),
  /** What the folder watcher changed in the index, at most once a second. */
  onLibraryChanged: (cb: (c: LibraryChanged) => void): Promise<UnlistenFn> =>
    listen<LibraryChanged>('library-changed', (e) => cb(e.payload)),
  onMlStatus: (cb: (s: MlStatus) => void): Promise<UnlistenFn> =>
    listen<MlStatus>('ml-status', (e) => cb(e.payload)),
  onPhoneDevices: (cb: (d: PhoneDevice[]) => void): Promise<UnlistenFn> =>
    listen<PhoneDevice[]>('phone-devices', (e) => cb(e.payload)),
  onImportStatus: (cb: (s: ImportStatus) => void): Promise<UnlistenFn> =>
    listen<ImportStatus>('import-status', (e) => cb(e.payload)),
  onWifiStatus: (cb: (s: WifiStatus) => void): Promise<UnlistenFn> =>
    listen<WifiStatus>('wifi-status', (e) => cb(e.payload)),
  onBackupStatus: (cb: (s: BackupStatus) => void): Promise<UnlistenFn> =>
    listen<BackupStatus>('backup-status', (e) => cb(e.payload)),
  onRestoreStatus: (cb: (s: RestoreStatus) => void): Promise<UnlistenFn> =>
    listen<RestoreStatus>('restore-status', (e) => cb(e.payload)),
  onCleanupStatus: (cb: (s: CleanupStatus) => void): Promise<UnlistenFn> =>
    listen<CleanupStatus>('cleanup-status', (e) => cb(e.payload)),
};

let mediaBase: string | null = null;

/**
 * URL of a media resource served by the `kho` custom protocol:
 * `kho://localhost/<kind>/<id>` on macOS/Linux, `http://kho.localhost/<kind>/<id>` on Windows/Android.
 * `convertFileSrc('')` yields the platform-specific base without percent-encoding our slashes.
 */
function khoBase(): string {
  if (mediaBase === null) {
    const base = convertFileSrc('', 'kho');
    mediaBase = base.endsWith('/') ? base : `${base}/`;
  }
  return mediaBase;
}

/** Map tiles go through the backend, which sends a proper User-Agent and keeps them for offline use. */
export function tileUrlTemplate(): string {
  return `${khoBase()}tile/{z}/{x}/{y}`;
}

export function mediaUrl(kind: MediaKind, id: number): string {
  return `${khoBase()}${kind}/${id}`;
}

/** Backend errors arrive as (Vietnamese) strings; normalise anything else. */
export function errorMessage(e: unknown): string {
  if (typeof e === 'string') return e;
  if (e instanceof Error) return e.message;
  return String(e);
}
