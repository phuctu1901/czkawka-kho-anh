// Dev-only synthetic backend for the iPhone import and backup pages (see fixture.ts). Generated data only.
//
// Pick a starting state with query parameters next to `?fixture`:
//   phone=none | locked | notready | ready (default) | tight | full | nonew | planerror | running | done | two
//   backup=client (default) | signin | key | dash | running | error | quota | restoring | restored
//          | remoteempty (nothing on Drive yet) | nosnapshot | remoteerror | snapshoterror
// From any state the commands keep working, so the whole flow can be clicked through.
import { emit } from '@tauri-apps/api/event';
import type {
  BackupConfig,
  BackupStatus,
  ImportPlan,
  ImportRecord,
  ImportStatus,
  PhoneDevice,
  RestoreStatus,
} from '../lib/types';

type Args = Record<string, unknown>;

const params = new URLSearchParams(location.search);
const phoneScenario = params.get('phone') ?? 'ready';
const backupScenario = params.get('backup') ?? 'client';
const GB = 1024 ** 3;
const TICK_MS = 400;

// ---- iPhone import ----

const iphone: PhoneDevice = {
  id: 'fixture-iphone',
  name: 'iPhone của Minh',
  locked: phoneScenario === 'locked',
  ready: phoneScenario !== 'locked' && phoneScenario !== 'notready',
  itemCount: phoneScenario === 'locked' || phoneScenario === 'notready' ? null : 8412,
};
const devices: PhoneDevice[] =
  phoneScenario === 'none'
    ? []
    : phoneScenario === 'two'
      ? [iphone, { id: 'fixture-ipad', name: 'iPad của Lan', locked: true, ready: false, itemCount: null }]
      : [iphone];

const NEW_ITEMS = phoneScenario === 'nonew' ? 0 : 1284;
const NEW_BYTES = phoneScenario === 'nonew' ? 0 : 9.6 * GB;
const IMPORT_ERRORS = [
  'IMG_7741.HEIC: iPhone ngắt kết nối khi đang chép',
  'IMG_7802.MOV: mã băm sau khi chép không khớp, đã bỏ bản chép',
  'IMG_7990.HEIC: tệp chỉ còn bản thu nhỏ trên iPhone (iCloud đang tối ưu dung lượng)',
];

let importStatus: ImportStatus = {
  running: false,
  stage: 'idle',
  done: 0,
  total: 0,
  doneBytes: 0,
  totalBytes: 0,
  errors: [],
  lastImportId: null,
};
let importHistory: ImportRecord[] = [
  { id: 4, deviceName: 'iPhone15,2 (Immich)', startedAt: '2026-12-22T21:02:00+07:00', fileCount: 64, bytes: 0.5 * GB, undone: false },
  { id: 3, deviceName: 'iPhone của Minh', startedAt: '2026-12-10T20:14:00+07:00', fileCount: 212, bytes: 1.7 * GB, undone: false },
  { id: 2, deviceName: 'iPhone của Minh', startedAt: '2026-11-02T08:40:00+07:00', fileCount: 1950, bytes: 14.2 * GB, undone: false },
  { id: 1, deviceName: 'iPad của Lan', startedAt: '2026-10-21T19:05:00+07:00', fileCount: 37, bytes: 0.2 * GB, undone: true },
];
let importTimer: ReturnType<typeof setInterval> | undefined;

function finishImport(cancelled: boolean) {
  clearInterval(importTimer);
  const id = Math.max(0, ...importHistory.map((r) => r.id)) + 1;
  importStatus = { ...importStatus, running: false, stage: 'idle', lastImportId: id };
  if (!cancelled) importStatus.errors = IMPORT_ERRORS;
  importHistory = [
    {
      id,
      deviceName: iphone.name,
      startedAt: new Date().toISOString(),
      fileCount: importStatus.done,
      bytes: importStatus.doneBytes,
      undone: false,
    },
    ...importHistory,
  ];
  void emit('import-status', importStatus);
}

function runImport(fromDone = 0) {
  clearInterval(importTimer);
  importStatus = {
    running: true,
    stage: fromDone ? 'copying' : 'listing',
    done: fromDone,
    total: NEW_ITEMS,
    doneBytes: (fromDone / NEW_ITEMS) * NEW_BYTES,
    totalBytes: NEW_BYTES,
    errors: fromDone ? IMPORT_ERRORS.slice(0, 1) : [],
    lastImportId: null,
  };
  importTimer = setInterval(() => {
    const done = Math.min(NEW_ITEMS, importStatus.done + 40);
    const frac = done / NEW_ITEMS;
    importStatus = {
      ...importStatus,
      done,
      doneBytes: frac * NEW_BYTES,
      stage: frac < 0.05 ? 'listing' : frac < 0.85 ? 'copying' : frac < 0.95 ? 'verifying' : 'indexing',
    };
    if (done >= NEW_ITEMS) finishImport(false);
    else void emit('import-status', importStatus);
  }, TICK_MS);
}

if (phoneScenario === 'running') runImport(520);
if (phoneScenario === 'done') {
  importStatus = {
    running: false,
    stage: 'idle',
    done: NEW_ITEMS - IMPORT_ERRORS.length,
    total: NEW_ITEMS,
    doneBytes: NEW_BYTES,
    totalBytes: NEW_BYTES,
    errors: IMPORT_ERRORS,
    lastImportId: 4,
  };
}

function plan(deviceId: string, destination: string | null): ImportPlan {
  if (phoneScenario === 'planerror') throw 'iPhone không trả lời. Hãy rút cáp rồi cắm lại.';
  const freeBytes = phoneScenario === 'full' ? 6.1 * GB : phoneScenario === 'tight' ? 10.2 * GB : 231 * GB;
  return {
    deviceId,
    total: 8412,
    newItems: NEW_ITEMS,
    newBytes: NEW_BYTES,
    alreadyInLibrary: 8412 - NEW_ITEMS,
    destination: destination ?? '/Users/demo/Pictures',
    freeBytes,
  };
}

// ---- backup ----

const backupStep = { client: 1, signin: 2, key: 3 }[backupScenario] ?? 4;
const TOTAL_FILES = 30193;
const TOTAL_BYTES = 136 * GB;

let backupConfig: BackupConfig = {
  enabled: backupStep === 4,
  hasKey: backupStep > 3,
  account: backupStep > 2 ? 'minh.demo@gmail.com' : null,
  clientIdSet: backupStep > 1,
  folderName: 'Kho Anh Backup',
  bandwidthLimitKbps: backupScenario === 'running' ? 8000 : null,
  autoBackup: backupStep === 4,
};

const startUploaded = backupScenario === 'dash' ? TOTAL_FILES : 11840;
let backupStatus: BackupStatus = {
  running: false,
  stage: 'idle',
  uploaded: backupStep === 4 ? startUploaded : 0,
  pending: backupStep === 4 ? TOTAL_FILES - startUploaded : TOTAL_FILES,
  failed: 0,
  total: TOTAL_FILES,
  uploadedBytes: backupStep === 4 ? (startUploaded / TOTAL_FILES) * TOTAL_BYTES : 0,
  totalBytes: TOTAL_BYTES,
  currentFile: null,
  speedBytesPerSec: 0,
  lastError: null,
  lastBackupAt: backupStep === 4 ? '2026-12-17T03:12:00+07:00' : null,
  driveUsedBytes: backupStep > 2 ? 61 * GB : null,
  driveLimitBytes: backupStep > 2 ? (backupScenario === 'quota' ? 100 * GB : 200 * GB) : null,
};
if (backupScenario === 'error') {
  backupStatus = {
    ...backupStatus,
    failed: 14,
    pending: backupStatus.pending - 14,
    lastError: 'Mất kết nối tới Google Drive khi đang tải IMG_20431.MOV (đã thử lại 5 lần)',
  };
}
let backupTimer: ReturnType<typeof setInterval> | undefined;

function runBackup() {
  clearInterval(backupTimer);
  backupStatus = { ...backupStatus, running: true, stage: 'encrypting' };
  let n = 0;
  backupTimer = setInterval(() => {
    n++;
    const step = Math.min(6, backupStatus.pending);
    const uploaded = backupStatus.uploaded + step;
    backupStatus = {
      ...backupStatus,
      stage: (['encrypting', 'uploading', 'uploading', 'verifying'] as const)[n % 4],
      uploaded,
      pending: backupStatus.pending - step,
      uploadedBytes: Math.min(TOTAL_BYTES, (uploaded / TOTAL_FILES) * TOTAL_BYTES),
      currentFile: `2024/07/IMG_${20000 + uploaded}.HEIC`,
      speedBytesPerSec: 950_000 + (n % 5) * 40_000,
    };
    if (backupStatus.pending === 0) {
      clearInterval(backupTimer);
      backupStatus = {
        ...backupStatus,
        running: false,
        stage: 'idle',
        currentFile: null,
        speedBytesPerSec: 0,
        lastBackupAt: new Date().toISOString(),
      };
    }
    void emit('backup-status', backupStatus);
  }, TICK_MS);
}
if (backupScenario === 'running') runBackup();

const RESTORE_ERRORS = [
  'a3f9…e1.age: tải về lỗi sau 5 lần thử',
  '77c0…4b.age: mã băm sau khi giải mã không khớp chỉ mục',
];
let restoreStatus: RestoreStatus = { running: false, done: 0, total: 0, doneBytes: 0, totalBytes: 0, errors: [] };
let restoreTimer: ReturnType<typeof setInterval> | undefined;

function runRestore(fromDone = 0) {
  clearInterval(restoreTimer);
  const total = 11840;
  const totalBytes = 53 * GB;
  restoreStatus = { running: true, done: fromDone, total, doneBytes: (fromDone / total) * totalBytes, totalBytes, errors: [] };
  restoreTimer = setInterval(() => {
    const done = Math.min(total, restoreStatus.done + 300);
    restoreStatus = {
      ...restoreStatus,
      done,
      doneBytes: (done / total) * totalBytes,
      errors: done > total / 2 ? RESTORE_ERRORS : [],
      running: done < total,
    };
    if (!restoreStatus.running) clearInterval(restoreTimer);
    void emit('restore-status', restoreStatus);
  }, TICK_MS);
}
if (backupScenario === 'restoring') runRestore(4200);
if (backupScenario === 'restored') {
  restoreStatus = { running: false, done: 11838, total: 11840, doneBytes: 53 * GB, totalBytes: 53 * GB, errors: RESTORE_ERRORS };
}

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

export const phoneBackupHandlers: Record<string, (a: Args) => unknown> = {
  phone_devices: () => devices,
  phone_plan_import: async ({ deviceId, destination }) => {
    await wait(500);
    return plan(deviceId as string, destination as string | null);
  },
  phone_start_import: () => runImport(),
  phone_cancel_import: () => finishImport(true),
  import_status: () => importStatus,
  import_history: () => importHistory,
  undo_import: ({ id }) => {
    const rec = importHistory.find((r) => r.id === id);
    if (!rec) throw 'Không tìm thấy lần nhập này';
    rec.undone = true;
    return { moved: rec.fileCount, errors: [] };
  },

  backup_config: () => backupConfig,
  backup_set_client: () => {
    backupConfig = { ...backupConfig, clientIdSet: true };
  },
  backup_sign_in: async () => {
    await wait(1500);
    backupConfig = { ...backupConfig, account: 'minh.demo@gmail.com' };
    backupStatus = { ...backupStatus, driveUsedBytes: 61 * GB, driveLimitBytes: 200 * GB };
    return backupConfig.account;
  },
  backup_sign_out: () => {
    backupConfig = { ...backupConfig, account: null };
  },
  backup_create_key: () => {
    backupConfig = { ...backupConfig, hasKey: true };
    return 'KHOANH-FIXTURE-7Q2M-XK4D-9PLA-T3VN-W8RC-5HJE-B6ZU-M1YG-DEMO';
  },
  backup_import_key: ({ recoveryCode }) => {
    if (!(recoveryCode as string).startsWith('KHOANH-')) throw 'Mã khôi phục không đúng định dạng';
    backupConfig = { ...backupConfig, hasKey: true };
  },
  backup_set_options: ({ enabled, autoBackup, bandwidthLimitKbps }) => {
    backupConfig = {
      ...backupConfig,
      enabled: enabled as boolean,
      autoBackup: autoBackup as boolean,
      bandwidthLimitKbps: bandwidthLimitKbps as number | null,
    };
  },
  backup_start: () => runBackup(),
  backup_stop: () => {
    clearInterval(backupTimer);
    backupStatus = { ...backupStatus, running: false, stage: 'idle', currentFile: null, speedBytesPerSec: 0 };
    void emit('backup-status', backupStatus);
  },
  backup_status: () => backupStatus,
  restore_start: () => runRestore(),
  restore_status: () => restoreStatus,
  backup_remote_summary: async () => {
    await wait(900);
    if (backupScenario === 'remoteerror') throw 'Không kết nối được Google Drive. Hãy kiểm tra mạng rồi thử lại.';
    if (backupScenario === 'remoteempty') return { files: 0, bytes: 0, manifestGeneration: 0, snapshotAt: null };
    return {
      files: backupStatus.uploaded,
      bytes: backupStatus.uploadedBytes,
      manifestGeneration: 42,
      snapshotAt: backupScenario === 'nosnapshot' ? null : '2026-12-17T03:12:00',
    };
  },
  restore_library_snapshot: async ({ target }) => {
    await wait(1500);
    if (backupScenario === 'snapshoterror') {
      throw `Không khôi phục bản chụp vào thư mục thư viện, hãy chọn thư mục khác: ${target as string}`;
    }
    return `${target as string}/library-restored-20261217-031200.db`;
  },
  restore_stop: () => {
    clearInterval(restoreTimer);
    restoreStatus = { ...restoreStatus, running: false };
    void emit('restore-status', restoreStatus);
  },
};
