// Dev-only synthetic backend for `pnpm dev` + `/?fixture`. Never imported in production builds
// (guarded by `import.meta.env.DEV` in main.ts). Data is generated, not real.
//
// Shell states next to `?fixture`:
//   welcome            no library folder yet
//   drive=offline      the library drive is unplugged (every asset offline)
//   index=running      a library scan in progress | index=empty  first scan of an empty library
//   ai=running         AI analysis in progress
//   watch=off | pending | replay | fullscan | live   folder watcher: not watching, changes waiting to settle,
//                      catching up from the system history, a full comparison as a job, or new photos arriving
//                      every few seconds (`library-changed`); the default is quietly watching
//   roots=two          a second library folder whose drive is unplugged | roots=error  saving the folders fails
//   fail=albums,people,search,timeline   those commands reject, to exercise error states
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import type {
  Album,
  AssetDetail,
  AssetFilter,
  AssetSummary,
  IndexStatus,
  MapPoint,
  Memory,
  MlStatus,
  Person,
  TimelineBucket,
} from '../lib/types';
import { cleanupHandlers } from './fixture-cleanup';
import { phoneBackupHandlers } from './fixture-phone-backup';
import { fixtureDims, fixtureIsVideo, rand } from './fixture-shared';
import { wifiHandlers } from './fixture-wifi';

const shell = new URLSearchParams(location.search);
const driveOffline = shell.get('drive') === 'offline';
const indexScenario = shell.get('index');
const watchScenario = shell.get('watch') ?? 'on';
const rootsScenario = shell.get('roots');
const ROOT = '/Users/demo/Pictures';
const OFFLINE_ROOT = '/Volumes/SSD gia đình/Ảnh';
let fullScanIntervalDays = 7;
const failing = new Set((shell.get('fail') ?? '').split(',').filter(Boolean));
const TARGET = indexScenario === 'empty' ? 0 : 24000;
const pad = (n: number) => String(n).padStart(2, '0');

interface Row extends AssetSummary {
  trashedAt: string | null;
  lat: number | null;
  lon: number | null;
  people: number[];
}

const PLACES: [number, number][] = [
  [21.028, 105.854],
  [10.776, 106.7],
  [16.054, 108.202],
  [12.238, 109.196],
  [11.94, 108.458],
  [35.68, 139.76],
  [48.857, 2.352],
];

function makeRow(id: number, takenAt: string | null): Row {
  const [width, height] = fixtureDims(id);
  const video = fixtureIsVideo(id);
  const r = rand(id, 7);
  const place = PLACES[Math.floor(rand(id, 8) * PLACES.length)];
  const hasGps = rand(id, 9) < 0.4;
  return {
    id,
    kind: video ? 'video' : 'image',
    width: rand(id, 10) < 0.01 ? 0 : width,
    height: rand(id, 10) < 0.01 ? 0 : height,
    takenAt,
    durationMs: video ? Math.floor(3000 + rand(id, 11) * 180000) : null,
    favorite: r < 0.04,
    broken: r > 0.997,
    offline: driveOffline || (r > 0.99 && r <= 0.997),
    livePhotoVideoId: !video && rand(id, 12) < 0.08 ? 1_000_000 + id : null,
    trashedAt: rand(id, 13) < 0.003 ? '2026-12-10T09:00:00' : null,
    lat: hasGps ? place[0] + (rand(id, 14) - 0.5) * 0.2 : null,
    lon: hasGps ? place[1] + (rand(id, 15) - 0.5) * 0.2 : null,
    people: rand(id, 16) < 0.25 ? [1 + Math.floor(rand(id, 17) * 14)] : [],
  };
}

const rows: Row[] = [];
{
  let id = 1;
  const today = new Date();
  const day = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
  while (rows.length < TARGET) {
    const isMemoryDay = day.getMonth() === today.getMonth() && day.getDate() === today.getDate();
    const seed = Math.floor(day.getTime() / 86400000);
    if (isMemoryDay || rand(seed, 20) < 0.3) {
      const n = isMemoryDay ? 4 + Math.floor(rand(seed, 21) * 5) : 1 + Math.floor(rand(seed, 21) ** 3 * 70);
      const times: number[] = [];
      for (let i = 0; i < n; i++) times.push(Math.floor(rand(seed * 100 + i, 22) * 86400));
      times.sort((a, b) => b - a);
      for (const s of times) {
        const ts = `${day.getFullYear()}-${pad(day.getMonth() + 1)}-${pad(day.getDate())}T${pad(Math.floor(s / 3600))}:${pad(Math.floor((s % 3600) / 60))}:${pad(s % 60)}`;
        rows.push(makeRow(id++, ts));
      }
    }
    day.setDate(day.getDate() - 1);
  }
  if (TARGET > 0) for (let i = 0; i < 120; i++) rows.push(makeRow(id++, null));
}

const people: Person[] = Array.from({ length: 14 }, (_, i) => ({
  id: i + 1,
  name: i < 6 ? ['Mẹ', 'Bố', 'Minh', 'Lan', 'Ông nội', 'Bà ngoại'][i] : null,
  faceCount: 0,
  coverFaceId: 5000 + i,
  hidden: i === 13,
}));
for (const r of rows) for (const p of r.people) people[p - 1].faceCount++;

let albums: (Album & { ids: Set<number> })[] = [
  { id: 1, name: 'Đà Lạt 2024', count: 0, coverId: null, updatedAt: '2026-11-02T10:00:00Z', ids: new Set() },
  { id: 2, name: 'Tết', count: 0, coverId: null, updatedAt: '2026-02-12T08:00:00Z', ids: new Set() },
  { id: 3, name: 'Gia đình', count: 0, coverId: null, updatedAt: '2026-12-01T08:00:00Z', ids: new Set() },
];
for (const r of rows.slice(200, 260)) albums[0].ids.add(r.id);
for (const r of rows.slice(3000, 3030)) albums[1].ids.add(r.id);
let nextAlbumId = 4;

let ml: MlStatus = {
  modelsReady: shell.get('ai') === 'running',
  downloading: false,
  downloadedBytes: 0,
  totalBytes: 0,
  clipDone: 0,
  facesDone: 0,
  total: rows.length,
  running: shell.get('ai') === 'running',
  preparing: false,
};
if (ml.running) {
  ml.clipDone = 9200;
  ml.facesDone = 8100;
  setInterval(() => {
    ml = { ...ml, clipDone: Math.min(ml.total, ml.clipDone + 7), facesDone: Math.min(ml.total, ml.facesDone + 6) };
    void emit('ml-status', ml);
  }, 1000);
}

const scan = { done: 9400, total: 24120 };

const byId = new Map(rows.map((r) => [r.id, r]));

function summary(r: Row): AssetSummary {
  const { trashedAt: _t, lat: _a, lon: _o, people: _p, ...s } = r;
  return s;
}

function matches(r: Row, f: AssetFilter = {}): boolean {
  if (!!f.trashed !== !!r.trashedAt) return false;
  if (f.favorites && !r.favorite) return false;
  if (f.undated && r.takenAt) return false;
  if (f.kind && r.kind !== f.kind) return false;
  if (f.personId != null && !r.people.includes(f.personId)) return false;
  if (f.albumId != null && !albums.find((a) => a.id === f.albumId)?.ids.has(r.id)) return false;
  return true;
}

const bucketKey = (r: Row) => (r.takenAt ? r.takenAt.slice(0, 7) : 'undated');

function albumView(a: (typeof albums)[number]): Album {
  const live = [...a.ids].filter((id) => !byId.get(id)?.trashedAt);
  return { id: a.id, name: a.name, count: live.length, coverId: live[0] ?? null, updatedAt: a.updatedAt };
}

function detail(id: number): AssetDetail {
  const r = byId.get(id);
  if (!r) throw 'Không tìm thấy ảnh';
  const ext = r.kind === 'video' ? 'MOV' : rand(id, 30) < 0.5 ? 'HEIC' : 'JPG';
  return {
    ...summary(r),
    path: `/Users/demo/Pictures/${r.takenAt?.slice(0, 4) ?? 'khac'}/IMG_${id}.${ext}`,
    fileName: `IMG_${id}.${ext}`,
    size: Math.floor(800_000 + rand(id, 31) * 6_000_000),
    modifiedAt: r.takenAt ?? '2020-01-01T00:00:00',
    dateSource: r.takenAt ? 'exif' : null,
    make: 'Apple',
    model: 'iPhone 15 Pro',
    lens: 'iPhone 15 Pro back triple camera 6.86mm f/1.78',
    fNumber: 1.78,
    exposureTime: 1 / 120,
    iso: 64,
    focalLength: 6.86,
    latitude: r.lat,
    longitude: r.lon,
    trashedAt: r.trashedAt,
    albums: albums.filter((a) => a.ids.has(id)).map((a) => ({ id: a.id, name: a.name })),
    people: r.people.map((p) => ({ id: p, name: people[p - 1].name, faceId: 5000 + p - 1 })),
    backupState: (['uploaded', 'uploaded', 'pending', 'failed', 'none'] as const)[Math.floor(rand(id, 32) * 5)],
  };
}

function indexStatus(): IndexStatus {
  const catchingUp = watchScenario === 'fullscan' || watchScenario === 'replay';
  const running = indexScenario === 'running' || indexScenario === 'empty' || catchingUp;
  const counted = indexScenario === 'running' || catchingUp;
  return {
    roots: rootsScenario === 'two' ? [ROOT, OFFLINE_ROOT] : [ROOT],
    offlineRoots: driveOffline ? [ROOT] : rootsScenario === 'two' ? [OFFLINE_ROOT] : [],
    running,
    stage: indexScenario === 'empty' ? 'scanning' : watchScenario === 'replay' ? 'reading' : running ? 'thumbnails' : 'idle',
    done: counted ? scan.done : 0,
    total: counted ? scan.total : 0,
    assetCount: rows.length,
    lastIndexedAt: indexScenario === 'empty' ? null : '2026-12-17T09:30:00+07:00',
    watching: driveOffline || watchScenario === 'off' ? [] : [ROOT],
    pendingChanges: watchScenario === 'pending' ? 3 : 0,
    lastChangeAt: watchScenario === 'off' ? null : '2026-12-23T07:12:40',
    catchUp: watchScenario === 'fullscan' ? 'fullScan' : watchScenario === 'replay' ? 'replay' : 'none',
  };
}
if (indexScenario === 'running' || watchScenario === 'fullscan' || watchScenario === 'replay') {
  if (watchScenario === 'replay') Object.assign(scan, { done: 12, total: 48 });
  setInterval(() => {
    scan.done = Math.min(scan.total, scan.done + (watchScenario === 'replay' ? 1 : 16));
    void emit('index-status', indexStatus());
  }, 1000);
}
// Photos copied into the library folder while the app is open: two new ones every few seconds, and now
// and then one of them is deleted again.
if (watchScenario === 'live') {
  let nextId = 2_000_000;
  const live: number[] = [];
  setInterval(() => {
    const now = new Date();
    const stamp = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}T${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`;
    const added = [nextId++, nextId++];
    for (const id of added) {
      const row = makeRow(id, stamp);
      rows.unshift(row);
      byId.set(id, row);
    }
    live.push(...added);
    const removed = live.length > 6 ? live.splice(0, 1) : [];
    for (const id of removed) {
      rows.splice(rows.findIndex((r) => r.id === id), 1);
      byId.delete(id);
    }
    void emit('library-changed', { added, changed: [], removed });
    void emit('index-status', indexStatus());
  }, 4000);
}

function failIf(name: string) {
  if (failing.has(name)) throw 'Không mở được cơ sở dữ liệu của Kho Ảnh (tệp đang bị khoá).';
}

type Args = Record<string, unknown>;

const handlers: Record<string, (a: Args) => unknown> = {
  get_roots: () => (new URLSearchParams(location.search).has('welcome') ? [] : indexStatus().roots),
  set_roots: ({ roots }) => {
    const list = roots as string[];
    if (rootsScenario === 'error') {
      throw `Hai thư mục thư viện trùng hoặc nằm trong nhau: ${list[0] ?? ROOT} và ${list[1] ?? `${ROOT}/2024`}`;
    }
    return null;
  },
  start_index: () => null,
  index_status: () => indexStatus(),
  scan_settings: () => ({ fullScanIntervalDays }),
  set_scan_settings: ({ settings }) => {
    fullScanIntervalDays = (settings as { fullScanIntervalDays: number }).fullScanIntervalDays;
  },
  timeline_buckets: ({ filter }) => {
    failIf('timeline');
    const counts = new Map<string, number>();
    for (const r of rows) if (matches(r, filter as AssetFilter)) counts.set(bucketKey(r), (counts.get(bucketKey(r)) ?? 0) + 1);
    const out: TimelineBucket[] = [...counts].map(([key, count]) => ({ key, count }));
    return out.sort((a, b) => (a.key === 'undated' ? 1 : b.key === 'undated' ? -1 : b.key.localeCompare(a.key)));
  },
  bucket_assets: ({ key, filter }) =>
    rows.filter((r) => bucketKey(r) === key && matches(r, filter as AssetFilter)).map(summary),
  asset_detail: ({ id }) => detail(id as number),
  set_favorite: ({ ids, favorite }) => {
    for (const id of ids as number[]) byId.get(id)!.favorite = favorite as boolean;
  },
  trash_assets: ({ ids }) => {
    for (const id of ids as number[]) byId.get(id)!.trashedAt = new Date().toISOString();
  },
  cleanup_trash: ({ ids }) => {
    for (const id of ids as number[]) byId.get(id)!.trashedAt = new Date().toISOString();
  },
  restore_assets: ({ ids }) => {
    for (const id of ids as number[]) byId.get(id)!.trashedAt = null;
  },
  empty_trash: ({ ids }) => {
    const target = (ids as number[] | null) ?? rows.filter((r) => r.trashedAt).map((r) => r.id);
    for (const id of target) {
      const i = rows.findIndex((r) => r.id === id);
      if (i >= 0) rows.splice(i, 1);
      byId.delete(id);
    }
    return { moved: target.length, errors: [] };
  },
  list_albums: () => {
    failIf('albums');
    return albums.map(albumView);
  },
  create_album: ({ name, ids }) => {
    const a = { id: nextAlbumId++, name: name as string, count: 0, coverId: null, updatedAt: new Date().toISOString(), ids: new Set(ids as number[]) };
    albums.push(a);
    return albumView(a);
  },
  rename_album: ({ id, name }) => {
    const a = albums.find((x) => x.id === id);
    if (a) a.name = name as string;
  },
  delete_album: ({ id }) => {
    albums = albums.filter((a) => a.id !== id);
  },
  add_to_album: ({ albumId, ids }) => {
    const a = albums.find((x) => x.id === albumId)!;
    for (const id of ids as number[]) a.ids.add(id);
  },
  remove_from_album: ({ albumId, ids }) => {
    const a = albums.find((x) => x.id === albumId)!;
    for (const id of ids as number[]) a.ids.delete(id);
  },
  memories: ({ today }) => {
    const md = (today as string).slice(5);
    const year = Number((today as string).slice(0, 4));
    const groups = new Map<number, AssetSummary[]>();
    for (const r of rows) {
      if (!r.takenAt || r.trashedAt || r.takenAt.slice(5, 10) !== md) continue;
      const y = Number(r.takenAt.slice(0, 4));
      if (y >= year) continue;
      groups.set(y, [...(groups.get(y) ?? []), summary(r)]);
    }
    const out: Memory[] = [...groups].map(([y, assets]) => ({ year: y, yearsAgo: year - y, assets }));
    return out.sort((a, b) => b.year - a.year);
  },
  map_points: ({ filter }) =>
    rows
      .filter((r) => r.lat != null && matches(r, filter as AssetFilter))
      .map((r): MapPoint => ({ id: r.id, lat: r.lat!, lon: r.lon! })),
  search_assets: ({ query, limit }) => {
    failIf('search');
    const q = (query as string).toLowerCase();
    return rows
      .filter((r) => !r.trashedAt && (`img_${r.id}`.includes(q) || (r.takenAt ?? '').includes(q)))
      .slice(0, limit as number)
      .map(summary);
  },
  list_people: ({ includeHidden }) => {
    failIf('people');
    return people.filter((p) => includeHidden || !p.hidden).sort((a, b) => b.faceCount - a.faceCount);
  },
  rename_person: ({ id, name }) => {
    people[(id as number) - 1].name = name as string;
  },
  merge_people: ({ targetId, sourceIds }) => {
    for (const r of rows) r.people = r.people.map((p) => ((sourceIds as number[]).includes(p) ? (targetId as number) : p));
    for (const s of sourceIds as number[]) {
      people[(targetId as number) - 1].faceCount += people[s - 1].faceCount;
      people[s - 1].faceCount = 0;
      people[s - 1].hidden = true;
    }
  },
  set_person_hidden: ({ id, hidden }) => {
    people[(id as number) - 1].hidden = hidden as boolean;
  },
  ml_status: () => ml,
  start_ml: () => {
    ml = { ...ml, modelsReady: true };
  },
  reveal_in_finder: () => null,
  'plugin:dialog|open': () => '/Users/demo/Pictures',
  ...phoneBackupHandlers,
  ...wifiHandlers,
  ...cleanupHandlers((id) => (byId.get(id) && !byId.get(id)!.trashedAt ? detail(id) : null)),
};

mockIPC(
  (cmd, payload) => {
    const h = handlers[cmd];
    if (!h) throw `fixture: unknown command ${cmd}`;
    // Simulate IPC latency so loading states are exercised.
    return new Promise((resolve, reject) =>
      setTimeout(() => {
        try {
          resolve(h((payload ?? {}) as Args) ?? null);
        } catch (e) {
          reject(e);
        }
      }, 30),
    );
  },
  { shouldMockEvents: true },
);

(window as unknown as { __TAURI_INTERNALS__: { convertFileSrc: (p: string) => string } }).__TAURI_INTERNALS__.convertFileSrc =
  (p: string) => `${location.origin}/__fixture/${p}`;

console.info(`[fixture] ${rows.length} synthetic assets`);
