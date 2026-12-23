// Virtualized timeline state: month buckets with estimated heights until loaded, justified day groups
// once loaded, and far-away buckets unloaded again. Plain objects + a `rev` counter keep Svelte's
// reactivity cheap for tens of thousands of assets.
import { api, errorMessage } from '../api';
import { t } from '../i18n';
import type { AssetChange } from '../stores/changes';
import type { AssetFilter, AssetSummary } from '../types';
import { dayKey, formatDayHeader, formatMonthHeader } from '../utils/date';
import { aspectOf, justify, type Box } from '../utils/layout';

export const MONTH_HEADER = 52;
export const DAY_HEADER = 44;
export const DAY_GAP = 12;
export const BUCKET_GAP = 20;
export const GAP = 4;

/** Load buckets within this many viewport heights; unload beyond the second number. */
const LOAD_SCREENS_BEFORE = 1.5;
const LOAD_SCREENS_AFTER = 2.5;
const UNLOAD_SCREENS = 8;

export interface DayGroup {
  key: string;
  label: string;
  /** Relative to the bucket top. */
  top: number;
  height: number;
  assets: AssetSummary[];
  /** Relative to the top of the day's grid (below its header). */
  boxes: Box[];
}

export interface Bucket {
  key: string;
  label: string;
  year: number | null;
  month: number | null;
  count: number;
  top: number;
  height: number;
  assets: AssetSummary[] | null;
  days: DayGroup[] | null;
  loading: Promise<void> | null;
  failed: boolean;
}

/** A place in the timeline to hold still while content around it changes. */
interface Anchor {
  /** Month at the top edge of the viewport and where it started. */
  key: string;
  top: number;
  /** A photo of that month in view and where it was; `null` when the month's start is in view. */
  id: number | null;
  y: number;
}

export function rowHeightFor(width: number): number {
  if (width < 500) return 110;
  if (width < 900) return 170;
  return 235;
}

export class TimelineModel {
  readonly filter: AssetFilter;
  buckets: Bucket[] = [];
  /** Bumped whenever geometry or content changes. */
  rev = $state(0);
  status = $state<'loading' | 'ready' | 'error'>('loading');
  error = $state<string | null>(null);
  totalHeight = $state(0);
  totalCount = $state(0);

  /** Called with a pixel delta when content above the viewport changed height. */
  onShift: ((delta: number) => void) | null = null;

  private width = 0;
  private rowHeight = 235;
  private viewTop = 0;
  private viewHeight = 800;
  private gen = 0;

  constructor(filter: AssetFilter) {
    this.filter = filter;
  }

  /**
   * Reads the month list. Called again whenever the library changed: months already on screen stay as
   * they are until their fresh content has arrived, and the scroll position stays on the same photos.
   */
  async load() {
    const gen = ++this.gen;
    try {
      const list = await api.timelineBuckets(this.filter);
      if (gen !== this.gen) return;
      const anchor = this.anchor();
      const old = new Map(this.buckets.map((b) => [b.key, b]));
      const stale: Bucket[] = [];
      this.buckets = list.map((tb) => {
        const prev = old.get(tb.key);
        if (prev?.assets) {
          // A request of the previous generation will be dropped; this one replaces it.
          prev.loading = null;
          if (prev.count !== tb.count) stale.push(prev);
          return prev;
        }
        const [y, m] = tb.key === 'undated' ? [null, null] : tb.key.split('-').map(Number);
        return {
          key: tb.key,
          label: formatMonthHeader(tb.key),
          year: y,
          month: m,
          count: tb.count,
          top: 0,
          height: 0,
          assets: null,
          days: null,
          loading: null,
          failed: false,
        };
      });
      this.status = 'ready';
      this.error = null;
      this.relayoutAll();
      this.keepInView(anchor);
      this.updateViewport(this.viewTop, this.viewHeight);
      for (const b of stale) void this.refetch(b);
    } catch (e) {
      if (gen !== this.gen) return;
      this.status = 'error';
      this.error = errorMessage(e);
    }
  }

  /**
   * What the top of the viewport shows now: the month there, and its first photo at or below the top
   * edge when that month starts above it. `skip` are photos about to disappear.
   */
  private anchor(skip?: Set<number>): Anchor | null {
    if (this.status !== 'ready' || this.buckets.length === 0) return null;
    const b = this.buckets[this.bucketIndexAt(this.viewTop)];
    const anchor: Anchor = { key: b.key, top: b.top, id: null, y: 0 };
    if (!b.days || b.top >= this.viewTop) return anchor;
    for (const d of b.days) {
      for (let i = 0; i < d.boxes.length; i++) {
        const y = b.top + d.top + DAY_HEADER + d.boxes[i].top;
        if (y >= this.viewTop && !skip?.has(d.assets[i].id)) return { ...anchor, id: d.assets[i].id, y };
      }
    }
    return anchor;
  }

  /** After content changed: scrolls by whatever the anchor moved, so the same photos stay in view. */
  private keepInView(anchor: Anchor | null) {
    if (!anchor || !this.onShift) return;
    const y = anchor.id == null ? null : this.assetY(anchor.id);
    const top = this.buckets.find((b) => b.key === anchor.key)?.top;
    const delta = y != null ? y - anchor.y : top != null ? top - anchor.top : 0;
    if (!delta) return;
    this.viewTop += delta;
    this.onShift(delta);
  }

  /** Fetches a month that is on screen again and swaps its content in place. */
  private async refetch(b: Bucket) {
    const gen = this.gen;
    try {
      const assets = await api.bucketAssets(b.key, this.filter);
      // Unloaded meanwhile, or a newer refresh took over.
      if (gen !== this.gen || !b.assets || !this.buckets.includes(b)) return;
      const anchor = this.anchor();
      b.assets = assets;
      b.count = assets.length;
      const { days, height } = this.layoutDays(b);
      b.days = days;
      b.height = height;
      if (assets.length === 0) this.buckets = this.buckets.filter((x) => x !== b);
      this.recomputeTops();
      this.keepInView(anchor);
      this.rev++;
      this.scheduleUpdate();
    } catch {
      // The month keeps what it shows; the next change tries again.
    }
  }

  setWidth(width: number) {
    const w = Math.floor(width);
    if (w === this.width || w <= 0) return;
    this.width = w;
    this.rowHeight = rowHeightFor(w);
    this.relayoutAll();
  }

  /** `top` is relative to the start of the bucket area. */
  updateViewport(top: number, height: number) {
    this.viewTop = top;
    this.viewHeight = height;
    if (this.status !== 'ready' || this.width === 0) return;
    const loadFrom = top - height * LOAD_SCREENS_BEFORE;
    const loadTo = top + height * (1 + LOAD_SCREENS_AFTER);
    const keepFrom = top - height * UNLOAD_SCREENS;
    const keepTo = top + height * (1 + UNLOAD_SCREENS);
    // Visible buckets first, then the prefetch margin.
    const wanted: number[] = [];
    for (let i = 0; i < this.buckets.length; i++) {
      const b = this.buckets[i];
      const bottom = b.top + b.height;
      if (bottom >= loadFrom && b.top <= loadTo) wanted.push(i);
      else if (b.assets && (bottom < keepFrom || b.top > keepTo)) {
        b.assets = null;
        b.days = null;
      }
    }
    wanted.sort((a, b) => this.distance(a) - this.distance(b));
    for (const i of wanted) void this.ensureLoaded(i);
  }

  private distance(i: number): number {
    const b = this.buckets[i];
    const mid = this.viewTop + this.viewHeight / 2;
    if (mid < b.top) return b.top - mid;
    if (mid > b.top + b.height) return mid - b.top - b.height;
    return 0;
  }

  ensureLoaded(i: number): Promise<void> {
    const b = this.buckets[i];
    if (!b || b.assets) return Promise.resolve();
    if (b.loading) return b.loading;
    const gen = this.gen;
    b.loading = api
      .bucketAssets(b.key, this.filter)
      .then((assets) => {
        if (gen !== this.gen) return;
        b.assets = assets;
        b.count = assets.length;
        b.failed = false;
        this.applyLayout(b);
      })
      .catch(() => {
        b.failed = true;
      })
      .finally(() => {
        b.loading = null;
        this.rev++;
        // Real heights differ from estimates: re-evaluate what is visible now.
        this.scheduleUpdate();
      });
    return b.loading;
  }

  private updatePending = false;

  private scheduleUpdate() {
    if (this.updatePending) return;
    this.updatePending = true;
    requestAnimationFrame(() => {
      this.updatePending = false;
      this.updateViewport(this.viewTop, this.viewHeight);
    });
  }

  // ---- layout ----

  private estimate(count: number): number {
    if (count === 0) return 0;
    const perRow = Math.max(1, (this.width + GAP) / (1.35 * this.rowHeight + GAP));
    const days = Math.min(count, Math.ceil(count / 10));
    const rows = Math.ceil(count / perRow + days * 0.5);
    return MONTH_HEADER + days * (DAY_HEADER + DAY_GAP) + rows * (this.rowHeight + GAP) + BUCKET_GAP;
  }

  private layoutDays(b: Bucket): { days: DayGroup[]; height: number } {
    const assets = b.assets ?? [];
    const days: DayGroup[] = [];
    let y = MONTH_HEADER;
    let start = 0;
    while (start < assets.length) {
      const key = b.key === 'undated' ? 'undated' : dayKey(assets[start].takenAt);
      let end = start + 1;
      if (b.key !== 'undated') while (end < assets.length && dayKey(assets[end].takenAt) === key) end++;
      else end = assets.length;
      const group = assets.slice(start, end);
      const layout = justify(
        group.map((a) => aspectOf(a.width, a.height)),
        this.width,
        this.rowHeight,
        GAP,
      );
      const height = DAY_HEADER + layout.height;
      days.push({
        key,
        label: b.key === 'undated' ? t.common.items(group.length) : formatDayHeader(key),
        top: y,
        height,
        assets: group,
        boxes: layout.boxes,
      });
      y += height + DAY_GAP;
      start = end;
    }
    return { days, height: assets.length ? y - DAY_GAP + BUCKET_GAP : 0 };
  }

  private applyLayout(b: Bucket) {
    const oldHeight = b.height;
    const { days, height } = this.layoutDays(b);
    b.days = days;
    if (height !== oldHeight) {
      const delta = height - oldHeight;
      const above = b.top + oldHeight <= this.viewTop + 1 && b.top < this.viewTop;
      b.height = height;
      this.recomputeTops();
      if (above && this.onShift) {
        this.viewTop += delta;
        this.onShift(delta);
      }
    }
  }

  private relayoutAll() {
    if (this.width === 0) return;
    for (const b of this.buckets) {
      if (b.assets) {
        const { days, height } = this.layoutDays(b);
        b.days = days;
        b.height = height;
      } else {
        b.days = null;
        b.height = this.estimate(b.count);
      }
    }
    this.recomputeTops();
    this.rev++;
  }

  private recomputeTops() {
    let y = 0;
    let count = 0;
    for (const b of this.buckets) {
      b.top = y;
      y += b.height;
      count += b.count;
    }
    this.totalHeight = y;
    this.totalCount = count;
  }

  // ---- queries ----

  bucketIndexAt(y: number): number {
    const list = this.buckets;
    let lo = 0;
    let hi = list.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (list[mid].top <= y) lo = mid;
      else hi = mid - 1;
    }
    return lo;
  }

  loadedAssets(): AssetSummary[] {
    const out: AssetSummary[] = [];
    for (const b of this.buckets) if (b.assets) out.push(...b.assets);
    return out;
  }

  /** Loads every bucket (used for whole-view actions such as "restore all"). */
  async allAssets(): Promise<AssetSummary[]> {
    await Promise.all(this.buckets.map((_, i) => this.ensureLoaded(i)));
    return this.loadedAssets();
  }

  private locate(id: number): { bi: number; ai: number } | null {
    for (let bi = 0; bi < this.buckets.length; bi++) {
      const a = this.buckets[bi].assets;
      if (!a) continue;
      const ai = a.findIndex((x) => x.id === id);
      if (ai >= 0) return { bi, ai };
    }
    return null;
  }

  /** Loaded assets between two ids (inclusive), in timeline order. */
  range(fromId: number, toId: number): AssetSummary[] {
    const all = this.loadedAssets();
    const i = all.findIndex((a) => a.id === fromId);
    const j = all.findIndex((a) => a.id === toId);
    if (i < 0 || j < 0) return [];
    return all.slice(Math.min(i, j), Math.max(i, j) + 1);
  }

  async neighbor(id: number, dir: 1 | -1): Promise<AssetSummary | null> {
    const loc = this.locate(id);
    if (!loc) return null;
    const here = this.buckets[loc.bi].assets!;
    if (here[loc.ai + dir]) return here[loc.ai + dir];
    for (let j = loc.bi + dir; j >= 0 && j < this.buckets.length; j += dir) {
      await this.ensureLoaded(j);
      const a = this.buckets[j]?.assets;
      if (a && a.length) return dir === 1 ? a[0] : a[a.length - 1];
    }
    return null;
  }

  /** Top and height (within the bucket area) of an asset tile, if loaded. */
  assetBox(id: number): { top: number; height: number } | null {
    for (const b of this.buckets) {
      if (!b.days) continue;
      for (const d of b.days) {
        const i = d.assets.findIndex((a) => a.id === id);
        if (i >= 0) return { top: b.top + d.top + DAY_HEADER + d.boxes[i].top, height: d.boxes[i].height };
      }
    }
    return null;
  }

  /** Tries again for a month whose photos failed to load. */
  retry(key: string) {
    const i = this.buckets.findIndex((b) => b.key === key);
    if (i < 0) return;
    this.buckets[i].failed = false;
    this.rev++;
    void this.ensureLoaded(i);
  }

  /** Absolute y (within the bucket area) of an asset tile, if loaded. */
  assetY(id: number): number | null {
    for (const b of this.buckets) {
      if (!b.days) continue;
      for (const d of b.days) {
        const i = d.assets.findIndex((a) => a.id === id);
        if (i >= 0) return b.top + d.top + DAY_HEADER + d.boxes[i].top;
      }
    }
    return null;
  }

  // ---- mutations ----

  applyChange(c: AssetChange) {
    const f = this.filter;
    switch (c.type) {
      case 'favorite':
        if (f.favorites && !c.favorite) this.removeIds(c.ids);
        else if (f.favorites && c.favorite) void this.load();
        else this.patch(c.ids, { favorite: c.favorite });
        break;
      case 'trashed':
        if (f.trashed) void this.load();
        else this.removeIds(c.ids);
        break;
      case 'restored':
        if (f.trashed) this.removeIds(c.ids);
        else void this.load();
        break;
      case 'deleted':
        this.removeIds(c.ids);
        break;
      case 'album-added':
        if (f.albumId === c.albumId) void this.load();
        break;
      case 'album-removed':
        if (f.albumId === c.albumId) this.removeIds(c.ids);
        break;
      case 'updated':
        this.refreshAssets(c.ids);
        break;
      case 'reload':
        void this.load();
        break;
    }
  }

  /** Months on screen that show one of `ids` are fetched again (a changed file may have a new date or size). */
  private refreshAssets(ids: number[]) {
    const set = new Set(ids);
    for (const b of this.buckets) if (b.assets?.some((a) => set.has(a.id))) void this.refetch(b);
  }

  private patch(ids: number[], patch: Partial<AssetSummary>) {
    const set = new Set(ids);
    let touched = false;
    for (const b of this.buckets) {
      if (!b.assets) continue;
      for (let i = 0; i < b.assets.length; i++) {
        if (set.has(b.assets[i].id)) {
          b.assets[i] = { ...b.assets[i], ...patch };
          touched = true;
        }
      }
      if (touched && b.days) {
        // Day groups hold slices; refresh them from the patched array without relayout.
        let k = 0;
        for (const d of b.days) {
          d.assets = b.assets.slice(k, k + d.assets.length);
          k += d.assets.length;
        }
      }
    }
    if (touched) this.rev++;
  }

  private removeIds(ids: number[]) {
    const set = new Set(ids);
    const anchor = this.anchor(set);
    let touched = false;
    for (const b of this.buckets) {
      if (!b.assets) continue;
      const kept = b.assets.filter((a) => !set.has(a.id));
      if (kept.length !== b.assets.length) {
        b.assets = kept;
        b.count = kept.length;
        const { days, height } = this.layoutDays(b);
        b.days = days;
        b.height = height;
        touched = true;
      }
    }
    if (!touched) {
      // Removed assets live in unloaded buckets: refresh counts from the backend.
      void this.load();
      return;
    }
    this.buckets = this.buckets.filter((b) => b.count > 0 || !b.assets);
    this.recomputeTops();
    this.keepInView(anchor);
    this.rev++;
    this.updateViewport(this.viewTop, this.viewHeight);
  }
}
