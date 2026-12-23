// Dev-only synthetic backend for the cleanup pages (see fixture.ts). Generated data only.
//
// Pick a starting state with `cleanup=` next to `?fixture`:
//   results (default) | never | clean | scanning | organizing | offline | busy | error
//   ignored   like results, with a few groups already dismissed ("Nhóm đã bỏ qua")
// From any state the commands keep working, so every flow can be clicked through.
import { emit } from '@tauri-apps/api/event';
import type {
  AssetDetail,
  BrokenItem,
  CleanupStatus,
  CleanupTool,
  DuplicateGroup,
  GoodCopy,
  GroupAsset,
  OrganizeItem,
  OrganizeOptions,
  OrganizePlan,
  OrganizeRecord,
  SimilarGroup,
} from '../lib/types';
import { rand } from './fixture-shared';

type Args = Record<string, unknown>;
/** Detail of a live (non-trashed) fixture asset, or `null`. */
type Lookup = (id: number) => AssetDetail | null;

const scenario = new URLSearchParams(location.search).get('cleanup') ?? 'results';
const MB = 1024 ** 2;
const TICK_MS = 400;
const ROOT = '/Users/demo/Pictures';
const pad = (n: number, w = 2) => String(n).padStart(w, '0');
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

const KEEP_DIRS = ['2023/Đà Lạt tháng 5', '2024/Tết Giáp Thìn', '2022/Sinh nhật Lan', '2021/Phú Quốc'];
const EXTRA_DIRS = [
  'Sao lưu cũ/iPhone của Minh/DCIM/100APPLE',
  'Tải về/Zalo',
  'immich/upload/library/3f2a9c1e-7b44-4d0a-9e51-6c0d2f8a1b77',
  'Ổ cứng cũ/Ảnh gia đình (bản sao)/Chưa phân loại/2019 - 2021/Linh tinh/Từ máy tính bàn',
];

function groupAsset(lookup: Lookup, id: number, over: Partial<GroupAsset>): GroupAsset | null {
  const d = lookup(id);
  if (!d) return null;
  return {
    id: d.id,
    kind: d.kind,
    width: d.width,
    height: d.height,
    takenAt: d.takenAt,
    durationMs: d.durationMs,
    favorite: d.favorite,
    broken: false,
    offline: false,
    livePhotoVideoId: d.livePhotoVideoId,
    path: d.path,
    fileName: d.fileName,
    size: d.size,
    inAlbums: 0,
    ...over,
  };
}

/** Stored scan result: asset ids plus the per-asset fields the scan decided. */
interface StoredGroup {
  id: number;
  size: number;
  members: { id: number; over: Partial<GroupAsset>; distance: number }[];
}

function makeGroups(count: number, firstId: number, similar: boolean): StoredGroup[] {
  const out: StoredGroup[] = [];
  for (let g = 0; g < count; g++) {
    const n = 2 + Math.floor(rand(g, similar ? 41 : 40) ** 2 * 4);
    const base = firstId + g * 6;
    const size = Math.floor((similar ? 1.5 : 9 - (g / count) * 8) * MB + rand(g, 42) * MB);
    const name = `IMG_${4000 + base}`;
    const ext = rand(g, 43) < 0.5 ? 'HEIC' : 'JPG';
    const members = Array.from({ length: n }, (_, i) => {
      const keep = i === 0;
      const dir = keep ? KEEP_DIRS[g % KEEP_DIRS.length] : EXTRA_DIRS[(g + i) % EXTRA_DIRS.length];
      const fileName = keep ? `${name}.${ext}` : i === 1 ? `${name} (1).${ext}` : `${name} copy ${i}.${ext}`;
      const over: Partial<GroupAsset> = {
        path: `${ROOT}/${dir}/${fileName}`,
        fileName,
        size: similar ? Math.floor(size / (i + 1)) : size,
        inAlbums: keep && g % 3 === 0 ? 1 + (g % 2) : 0,
        favorite: keep && g % 5 === 0,
        offline: !keep && g === 3,
      };
      if (similar && !keep) {
        over.width = Math.round(4032 / (i + 1));
        over.height = Math.round(3024 / (i + 1));
      }
      if (similar && !keep && g % 4 === 1) over.takenAt = null;
      return { id: base + i, over, distance: keep ? 0 : 1 + Math.floor(rand(base + i, 44) * 40) };
    });
    out.push({ id: g + 1, size, members });
  }
  return out;
}

const BROKEN_ERRORS = [
  'Tệp JPEG bị cắt cụt: thiếu dữ liệu ở cuối tệp',
  'Không giải mã được HEIC: thiếu khối dữ liệu ảnh chính',
  'Tệp dài 0 byte',
  'Phần đầu tệp không phải định dạng ảnh nào đã biết',
];

interface StoredBroken {
  id: number;
  error: string;
  good: (GoodCopy & { assetId: number | null }) | null;
}

function makeBroken(count: number, firstId: number): StoredBroken[] {
  return Array.from({ length: count }, (_, i) => {
    const id = firstId + i * 2;
    const kind = i % 3 === 2 ? null : (['nameAndSize', 'name', 'nameAndSize', 'size'] as const)[i % 4];
    const outside = i === 4;
    return {
      id,
      error: BROKEN_ERRORS[i % BROKEN_ERRORS.length],
      good: kind && {
        assetId: outside ? null : id + 1,
        path: outside
          ? `/Volumes/Ổ dự phòng/Ảnh/IMG_${6000 + id}.JPG`
          : `${ROOT}/${KEEP_DIRS[i % KEEP_DIRS.length]}/IMG_${6000 + id}.JPG`,
        matchedBy: kind,
        reliable: kind !== 'size',
      },
    };
  });
}

export function cleanupHandlers(lookup: Lookup): Record<string, (a: Args) => unknown> {
  const empty = scenario === 'never' || scenario === 'clean';
  const full = {
    duplicates: makeGroups(53, 300, false),
    similar: makeGroups(23, 900, true),
    broken: makeBroken(46, 1300),
  };
  let duplicates = empty ? [] : full.duplicates;
  let similar = empty ? [] : full.similar;
  let broken = empty ? [] : full.broken;
  /** Groups dismissed with "Bỏ qua nhóm"; they come back through `cleanup_unignore_group`. */
  const ignored: Record<'duplicates' | 'similar', StoredGroup[]> = { duplicates: [], similar: [] };
  if (scenario === 'ignored') {
    ignored.duplicates = duplicates.slice(4, 7);
    ignored.similar = similar.slice(2, 4);
    duplicates = duplicates.filter((g) => !ignored.duplicates.includes(g));
    similar = similar.filter((g) => !ignored.similar.includes(g));
  }

  const scanned = scenario === 'never' ? null : '2026-12-17T21:40:00+07:00';
  let status: CleanupStatus = {
    running: false,
    tool: scenario === 'offline' ? 'duplicates' : null,
    stage: 'idle',
    done: 0,
    total: 0,
    doneBytes: 0,
    totalBytes: 0,
    errors: [],
    errorCount: 0,
    lastError: null,
    stopped: false,
    skippedOffline: scenario === 'offline' ? 2140 : 0,
    finishedAt: { duplicates: scanned, similar: scanned, broken: scanned, organize: null },
  };
  let timer: ReturnType<typeof setInterval> | undefined;

  function liveGroups(list: StoredGroup[]) {
    return list
      .map((g) => ({
        g,
        assets: g.members
          .map((m) => {
            const a = groupAsset(lookup, m.id, m.over);
            return a && { ...a, distance: m.distance };
          })
          .filter((a) => a !== null),
      }))
      .filter((x) => x.assets.length >= 2);
  }

  function duplicateGroups(list = duplicates): DuplicateGroup[] {
    return liveGroups(list)
      .map(({ g, assets }) => ({
        id: g.id,
        size: g.size,
        // Byte-identical files share every decoded property.
        assets: assets.map(({ distance: _d, ...a }) => ({
          ...a,
          kind: assets[0].kind,
          width: assets[0].width,
          height: assets[0].height,
          durationMs: assets[0].durationMs,
          takenAt: assets[0].takenAt,
        })),
        suggestedKeepId: assets[0].id,
        wastedBytes: g.size * (assets.length - 1),
      }))
      .sort((a, b) => b.wastedBytes - a.wastedBytes);
  }

  function similarGroups(list = similar): SimilarGroup[] {
    return liveGroups(list).map(({ g, assets }) => ({ id: g.id, assets, suggestedKeepId: assets[0].id }));
  }

  function brokenItems(): BrokenItem[] {
    const out: BrokenItem[] = [];
    for (const b of broken) {
      const asset = groupAsset(lookup, b.id, { broken: true, width: 0, height: 0 });
      if (!asset) continue;
      const good = b.good && (b.good.assetId == null || lookup(b.good.assetId)) ? b.good : null;
      out.push({ asset, error: b.error, goodCopy: good });
    }
    return out;
  }

  const STAGES: Record<CleanupTool, string[]> = {
    duplicates: ['grouping', 'hashing'],
    similar: ['grouping', 'hashing'],
    broken: ['matching', 'checking'],
    organize: ['moving'],
  };

  function run(tool: CleanupTool, total: number, fromDone: number, onDone: () => void) {
    clearInterval(timer);
    const stages = STAGES[tool];
    const step = Math.ceil(total / 14);
    const stageAt = (done: number) => stages[Math.min(stages.length - 1, Math.floor((done / total) * stages.length))];
    status = {
      ...status,
      running: true,
      tool,
      stage: stageAt(fromDone),
      done: fromDone,
      total,
      stopped: false,
      lastError: null,
      skippedOffline: scenario === 'scanning' ? 37 : 0,
    };
    timer = setInterval(() => {
      const done = Math.min(total, status.done + step);
      status = { ...status, done, stage: stageAt(done) };
      if (done >= total) finish(onDone);
      else void emit('cleanup-status', status);
    }, TICK_MS);
  }

  function finish(onDone: () => void) {
    clearInterval(timer);
    const tool = status.tool!;
    onDone();
    status = {
      ...status,
      running: false,
      stage: 'idle',
      finishedAt: { ...status.finishedAt, [tool]: new Date().toISOString() },
    };
    void emit('cleanup-status', status);
  }

  function startScan(tool: CleanupTool) {
    if (status.running) throw 'Một công cụ dọn dẹp khác đang chạy.';
    run(tool, 24120, 0, () => {
      if (scenario === 'clean') return;
      if (tool === 'duplicates') duplicates = full.duplicates;
      if (tool === 'similar') similar = full.similar;
      if (tool === 'broken') broken = full.broken;
    });
  }

  // ---- organize ----

  let planOptions: OrganizeOptions | null = null;
  let plan: OrganizePlan | null = null;
  let history: OrganizeRecord[] =
    scenario === 'never'
      ? []
      : [
          { id: 2, startedAt: '2026-12-12T20:05:00+07:00', moved: 3120, undone: false, root: ROOT },
          { id: 1, startedAt: '2026-11-30T09:12:00+07:00', moved: 412, undone: true, root: ROOT },
        ];

  const SOURCES = ['exif', 'exif', 'fileName', 'exif', 'folderName', 'modificationTime', null];

  function makePlan(o: OrganizeOptions): OrganizePlan {
    const made = computePlan(o);
    plan = made;
    return made;
  }

  function computePlan(o: OrganizeOptions): OrganizePlan {
    if (scenario === 'offline') throw `Ổ đĩa chứa thư mục "${o.root ?? ROOT}" chưa được cắm. Hãy cắm ổ rồi thử lại.`;
    const toMove = scenario === 'clean' ? 0 : o.includeVideos ? 18432 : 17105;
    planOptions = o;
    return {
      toMove,
      alreadyInPlace: 24120 - toMove - (o.includeVideos ? 0 : 1327),
      undated: toMove ? 120 : 0,
      conflictsRenamed: toMove ? 14 : 0,
      bytes: toMove * 3.4 * MB,
      identicalSkipped: toMove ? 3 : 0,
    };
  }

  function planItems(offset: number, limit: number): OrganizeItem[] {
    if (!plan || !planOptions) throw 'Chưa có kế hoạch sắp xếp.';
    const o = planOptions;
    const root = o.root ?? ROOT;
    const out: OrganizeItem[] = [];
    for (let i = offset; i < Math.min(plan.toMove, offset + limit); i++) {
      const dateSource = SOURCES[i % SOURCES.length];
      const y = 2018 + Math.floor(rand(i, 50) * 9);
      const m = pad(1 + Math.floor(rand(i, 51) * 12));
      const d = pad(1 + Math.floor(rand(i, 52) * 28));
      const folder = !dateSource
        ? o.undatedFolder
        : o.layout === 'year'
          ? `${y}`
          : o.layout === 'yearMonth'
            ? `${y}/${m}`
            : `${y}/${m}/${d}`;
      const name = `IMG_${pad(1000 + i, 5)}`;
      const ext = i % 9 === 0 ? 'MOV' : 'HEIC';
      out.push({
        id: 5000 + i,
        from: `${root}/${EXTRA_DIRS[i % EXTRA_DIRS.length]}/${name}.${ext}`,
        to: `${root}/${folder}/${name}${i % 40 === 7 ? ' (2)' : ''}.${ext}`,
        dateSource,
      });
    }
    return out;
  }

  function applyPlan(fromDone = 0) {
    if (scenario === 'busy') throw 'Đang nhập ảnh từ iPhone. Hãy chờ nhập xong rồi sắp xếp.';
    if (status.running) throw 'Một công cụ dọn dẹp khác đang chạy.';
    const total = plan?.toMove ?? 18432;
    run('organize', total, fromDone, () => {
      history = [
        { id: Math.max(0, ...history.map((r) => r.id)) + 1, startedAt: new Date().toISOString(), moved: total, undone: false, root: planOptions?.root ?? ROOT },
        ...history,
      ];
      plan = null;
    });
  }

  if (scenario === 'scanning') run('duplicates', 24120, 9000, () => {});
  if (scenario === 'organizing') applyPlan(6200);

  function page<T>(list: T[], { offset, limit }: Args): T[] {
    if (scenario === 'error') throw 'Không mở được cơ sở dữ liệu của Kho Ảnh (tệp đang bị khoá).';
    return list.slice(offset as number, (offset as number) + (limit as number));
  }

  return {
    cleanup_start: ({ tool }) => startScan(tool as CleanupTool),
    cleanup_stop: () => {
      if (!status.running) return;
      clearInterval(timer);
      status = { ...status, running: false, stage: 'idle', stopped: true };
      void emit('cleanup-status', status);
    },
    cleanup_status: () => status,
    duplicate_groups: (a) => {
      const all = duplicateGroups();
      return { total: all.length, wastedBytes: all.reduce((s, g) => s + g.wastedBytes, 0), groups: page(all, a) };
    },
    similar_groups: (a) => {
      const all = similarGroups();
      return { total: all.length, groups: page(all, a) };
    },
    broken_items: (a) => {
      const all = brokenItems();
      const wanted = all.filter((i) => !a.filter || (a.filter === 'withGoodCopy') === !!i.goodCopy);
      return { total: all.length, withGoodCopy: all.filter((i) => i.goodCopy).length, items: page(wanted, a) };
    },
    cleanup_select_extras: ({ tool }) =>
      tool === 'broken'
        ? brokenItems()
            .filter((i) => i.goodCopy?.reliable)
            .map((i) => i.asset.id)
        : (tool === 'duplicates' ? duplicateGroups() : similarGroups()).flatMap((g) =>
            g.assets.filter((x) => x.id !== g.suggestedKeepId).map((x) => x.id),
          ),
    cleanup_ignore_group: ({ tool, groupId }) => {
      const kind = tool === 'duplicates' ? 'duplicates' : 'similar';
      const group = (kind === 'duplicates' ? duplicates : similar).find((g) => g.id === groupId);
      if (!group) return;
      ignored[kind].push(group);
      if (kind === 'duplicates') duplicates = duplicates.filter((g) => g !== group);
      else similar = similar.filter((g) => g !== group);
    },
    cleanup_unignore_group: ({ tool, groupId }) => {
      const kind = tool === 'duplicates' ? 'duplicates' : 'similar';
      const group = ignored[kind].find((g) => g.id === groupId);
      if (!group) throw 'Không tìm thấy nhóm đã bỏ qua này';
      ignored[kind] = ignored[kind].filter((g) => g !== group);
      if (kind === 'duplicates') duplicates = [...duplicates, group].sort((a, b) => a.id - b.id);
      else similar = [...similar, group].sort((a, b) => a.id - b.id);
    },
    cleanup_ignored_groups: ({ tool }) => {
      if (scenario === 'error') throw 'Không mở được cơ sở dữ liệu của Kho Ảnh (tệp đang bị khoá).';
      if (tool === 'duplicates') {
        const groups = duplicateGroups(ignored.duplicates);
        return { total: groups.length, wastedBytes: groups.reduce((s, g) => s + g.wastedBytes, 0), groups };
      }
      const groups = similarGroups(ignored.similar);
      return { total: groups.length, groups };
    },
    organize_last_plan: () => (plan && planOptions ? { options: planOptions, plan } : null),
    organize_plan: async ({ options }) => {
      await wait(700);
      return makePlan(options as OrganizeOptions);
    },
    organize_plan_items: ({ offset, limit }) => planItems(offset as number, limit as number),
    organize_apply: () => applyPlan(),
    organize_history: () => history,
    organize_undo: ({ id }) => {
      const rec = history.find((r) => r.id === id);
      if (!rec) throw 'Không tìm thấy lần sắp xếp này';
      rec.undone = true;
      return { moved: rec.moved, errors: [] };
    },
  };
}
