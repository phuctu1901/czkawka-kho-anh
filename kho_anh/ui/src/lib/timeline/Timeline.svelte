<script lang="ts">
  import { mdiCheckCircle, mdiCircleOutline, mdiMinusCircleOutline, mdiRefresh } from '@mdi/js';
  import { tick, untrack, type Snippet } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import Tile from '../components/Tile.svelte';
  import { t } from '../i18n';
  import { onChange } from '../stores/changes';
  import { dialogs } from '../stores/dialogs.svelte';
  import { selection, type SelectionContext } from '../stores/selection.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { viewer } from '../stores/viewer.svelte';
  import type { AssetSummary } from '../types';
  import { isTyping, tileInAdjacentRow } from '../utils/focus';
  import { DAY_HEADER, MONTH_HEADER, BUCKET_GAP, type DayGroup, type TimelineModel } from './model.svelte';
  import Scrubber from './Scrubber.svelte';

  let {
    model,
    context = { kind: 'library' },
    top,
    empty,
  }: {
    model: TimelineModel;
    context?: SelectionContext;
    top?: Snippet;
    empty?: Snippet;
  } = $props();

  const PAD_LEFT = 24;
  const PAD_RIGHT = 72;

  let scroller: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  let viewHeight = $state(0);
  let topOffset = $state(0);
  let scrolling = $state(false);
  let scrollTimer: ReturnType<typeof setTimeout> | undefined;
  let frame = 0;
  /** Asset that owns the grid's tab stop once the keyboard has been used. */
  let focusId = $state<number | null>(null);

  const viewTop = $derived(scrollTop - topOffset);

  $effect(() => {
    const m = model;
    const el = scroller;
    if (!el) return;
    selection.context = context;
    m.onShift = (delta) => {
      el.scrollTop += delta;
      scrollTop = el.scrollTop;
    };
    const ro = new ResizeObserver(() => {
      viewHeight = el.clientHeight;
      m.setWidth(el.clientWidth - PAD_LEFT - PAD_RIGHT);
      m.updateViewport(el.scrollTop - topOffset, el.clientHeight);
    });
    ro.observe(el);
    const off = onChange((c) => m.applyChange(c));
    if (untrack(() => m.status) === 'loading') void m.load();
    return () => {
      ro.disconnect();
      off();
      m.onShift = null;
    };
  });

  function onScroll() {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      if (!scroller) return;
      scrollTop = scroller.scrollTop;
      model.updateViewport(scrollTop - topOffset, viewHeight);
    });
    scrolling = true;
    clearTimeout(scrollTimer);
    scrollTimer = setTimeout(() => (scrolling = false), 900);
  }

  function seek(y: number) {
    if (scroller) scroller.scrollTop = topOffset + y;
  }

  interface VisibleDay {
    day: DayGroup;
    tiles: number[];
  }

  const visible = $derived.by(() => {
    void model.rev;
    const overscan = viewHeight * 0.75;
    const from = viewTop - overscan;
    const to = viewTop + viewHeight + overscan;
    const out: { bucket: (typeof model.buckets)[number]; days: VisibleDay[] }[] = [];
    // The one tile Tab lands on: the keyboard's last tile while it is rendered, else the first in view.
    let firstInView: number | null = null;
    let focusRendered = false;
    for (const b of model.buckets) {
      if (b.top + b.height < from) continue;
      if (b.top > to) break;
      const days: VisibleDay[] = [];
      if (b.days) {
        for (const d of b.days) {
          const dTop = b.top + d.top;
          if (dTop + d.height < from || dTop > to) continue;
          const tiles: number[] = [];
          for (let i = 0; i < d.boxes.length; i++) {
            const box = d.boxes[i];
            const y = dTop + DAY_HEADER + box.top;
            if (y + box.height >= from && y <= to) {
              tiles.push(i);
              if (firstInView === null && y >= viewTop) firstInView = d.assets[i].id;
              if (d.assets[i].id === focusId) focusRendered = true;
            }
          }
          days.push({ day: d, tiles });
        }
      }
      out.push({ bucket: b, days });
    }
    return { buckets: out, tabStop: focusRendered ? focusId : firstInView };
  });

  function toggle(asset: AssetSummary, e: { shiftKey: boolean }) {
    if (e.shiftKey && selection.anchor != null && selection.anchor !== asset.id) {
      const list = model.range(selection.anchor, asset.id);
      if (list.length) {
        selection.setMany(list, true);
        selection.anchor = asset.id;
        return;
      }
    }
    selection.toggle(asset);
  }

  function open(asset: AssetSummary) {
    viewer.open(
      asset,
      {
        neighbor: (id, dir) => model.neighbor(id, dir),
        onClose: (id) => revealAsset(id),
      },
      context,
    );
  }

  function revealAsset(id: number) {
    const y = model.assetY(id);
    if (y == null || !scroller) return;
    if (y < viewTop || y > viewTop + viewHeight - 120) scroller.scrollTop = topOffset + y - viewHeight / 3;
    // The viewer took focus; hand it back to the photo it ended on.
    void focusAsset(id);
  }

  /** Applies a programmatic scroll now instead of on the next frame, so the target tile gets rendered. */
  function syncScroll() {
    if (!scroller) return;
    scrollTop = scroller.scrollTop;
    model.updateViewport(scrollTop - topOffset, viewHeight);
  }

  /** Moves keyboard focus to a loaded asset, scrolling only as far as needed to show it whole. */
  async function focusAsset(id: number) {
    const box = model.assetBox(id);
    if (!box || !scroller) return;
    const above = viewTop + DAY_HEADER + 8;
    const below = viewTop + viewHeight - 8;
    if (box.top < above) scroller.scrollTop = topOffset + box.top - DAY_HEADER - 8;
    else if (box.top + box.height > below) scroller.scrollTop = topOffset + box.top + box.height - viewHeight + 8;
    syncScroll();
    focusId = id;
    await tick();
    scroller?.querySelector<HTMLElement>(`[data-asset-id="${id}"]`)?.focus({ preventScroll: true });
  }

  /** Arrow keys walk the grid from the focused tile. */
  function onGridKeydown(e: KeyboardEvent) {
    const el = e.target as HTMLElement;
    if (!el.dataset?.assetId || e.metaKey || e.ctrlKey || e.altKey) return;
    const id = Number(el.dataset.assetId);
    const horizontal = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
    const vertical = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (!horizontal && !vertical) return;
    e.preventDefault();
    const inGrid = vertical && scroller ? tileInAdjacentRow(scroller, el, vertical) : null;
    if (inGrid != null) void focusAsset(inGrid);
    else void model.neighbor(id, (horizontal || vertical) as 1 | -1).then((a) => a && focusAsset(a.id));
  }

  /** Only asked while something is selected, so plain scrolling does no per-day work. */
  function dayState(d: DayGroup): 'all' | 'some' | 'none' {
    if (selection.size === 0 || d.assets.length === 0) return 'none';
    let n = 0;
    for (const a of d.assets) if (selection.has(a.id)) n++;
    return n === 0 ? 'none' : n === d.assets.length ? 'all' : 'some';
  }

  function toggleDay(d: DayGroup) {
    selection.setMany(d.assets, dayState(d) !== 'all');
  }

  function onKeydown(e: KeyboardEvent) {
    if (viewer.asset || dialogs.anyOpen) return;
    if (isTyping(e.target)) return;
    if (e.key === 'Escape' && selection.size) {
      selection.clear();
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      const loaded = model.loadedAssets();
      selection.setMany(loaded, true);
      // Months far from the viewport are not in memory; say so instead of implying "everything".
      if (loaded.length < model.totalCount) toasts.show(t.timeline.selectedLoaded(loaded.length, model.totalCount), 'info', 7000);
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="timeline">
  <div class="scroller" bind:this={scroller} onscroll={onScroll}>
    <div class="top" bind:clientHeight={topOffset}>
      {@render top?.()}
    </div>

    {#if model.status === 'loading'}
      <div class="loading" role="status" aria-label={t.common.loading} style="margin-left: {PAD_LEFT}px; margin-right: {PAD_RIGHT}px">
        <div class="loading-month skeleton-block"></div>
        <div class="skeleton static"></div>
      </div>
    {:else if model.status === 'error'}
      <div class="empty-state" role="alert">
        <h2>{t.timeline.loadError}</h2>
        <p>{t.common.errorHint}</p>
        <p class="detail">{model.error}</p>
        <button class="btn" onclick={() => model.load()}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
      </div>
    {:else if model.buckets.length === 0}
      {#if empty}
        {@render empty()}
      {:else}
        <div class="empty-state">
          <h2>{t.timeline.empty}</h2>
        </div>
      {/if}
    {:else}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="grid"
        style="height: {model.totalHeight}px; margin-left: {PAD_LEFT}px; margin-right: {PAD_RIGHT}px"
        onkeydown={onGridKeydown}
      >
        {#each visible.buckets as v (v.bucket.key)}
          <section class="bucket" style="top: {v.bucket.top}px; height: {v.bucket.height}px">
            <h2 class="month" style="height: {MONTH_HEADER}px">{v.bucket.label}</h2>
            {#if !v.bucket.days}
              {#if v.bucket.failed}
                <div class="month-error" style="top: {MONTH_HEADER}px" role="alert">
                  {t.timeline.monthError}
                  <button class="btn" onclick={() => model.retry(v.bucket.key)}>
                    <Icon path={mdiRefresh} size={20} />{t.common.retry}
                  </button>
                </div>
              {:else}
                <div class="skeleton" style="top: {MONTH_HEADER}px; bottom: {BUCKET_GAP}px"></div>
              {/if}
            {/if}
            {#each v.days as vd (vd.day.key)}
              {@const state = dayState(vd.day)}
              {@const dayLabel = state === 'all' ? t.timeline.deselectDay : t.timeline.selectDay}
              <div class="day" style="top: {vd.day.top}px; height: {vd.day.height}px">
                <div class="day-header" style="height: {DAY_HEADER}px">
                  <button
                    class="day-check"
                    class:show={selection.size > 0}
                    class:on={state !== 'none'}
                    title={dayLabel}
                    aria-label={`${dayLabel}: ${vd.day.label}`}
                    onclick={() => toggleDay(vd.day)}
                  >
                    <Icon
                      path={state === 'all' ? mdiCheckCircle : state === 'some' ? mdiMinusCircleOutline : mdiCircleOutline}
                      size={22}
                    />
                  </button>
                  <h3>{vd.day.label}</h3>
                </div>
                <div class="day-grid" style="top: {DAY_HEADER}px">
                  {#each vd.tiles as i (vd.day.assets[i].id)}
                    {@const a = vd.day.assets[i]}
                    {@const box = vd.day.boxes[i]}
                    <Tile
                      asset={a}
                      left={box.left}
                      top={box.top}
                      width={box.width}
                      height={box.height}
                      selected={selection.has(a.id)}
                      selecting={selection.size > 0}
                      focusable={a.id === visible.tabStop}
                      label={vd.day.label}
                      ontoggle={toggle}
                      onopen={open}
                    />
                  {/each}
                </div>
              </div>
            {/each}
          </section>
        {/each}
      </div>
    {/if}
  </div>

  {#if model.status === 'ready' && model.buckets.length > 0}
    <Scrubber {model} {viewTop} {viewHeight} {scrolling} onseek={seek} />
  {/if}
</div>

<style>
  .timeline {
    position: relative;
    height: 100%;
    overflow: hidden;
  }
  .scroller {
    height: 100%;
    overflow-y: auto;
    overflow-x: hidden;
    scrollbar-width: none;
    overscroll-behavior: contain;
  }
  .scroller::-webkit-scrollbar {
    display: none;
  }
  .loading {
    padding-top: 24px;
  }
  .loading-month {
    width: 180px;
    height: 22px;
    border-radius: 6px;
    margin-bottom: 52px;
  }
  .skeleton.static {
    position: static;
    height: 480px;
  }
  .month-error {
    position: absolute;
    left: 0;
    right: 0;
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 16px 0;
    color: var(--fg-muted);
  }
  .grid {
    position: relative;
  }
  .bucket {
    position: absolute;
    left: 0;
    right: 0;
  }
  .month {
    margin: 0;
    display: flex;
    align-items: flex-end;
    padding-bottom: 6px;
    font-size: 20px;
    font-weight: 500;
    letter-spacing: -0.01em;
  }
  .skeleton {
    position: absolute;
    left: 0;
    right: 0;
    border-radius: 4px;
    background-color: var(--tile-bg);
    opacity: 0.55;
    background-image:
      linear-gradient(90deg, var(--bg) 4px, transparent 4px),
      linear-gradient(180deg, var(--bg) 4px, transparent 4px);
    background-size:
      240px 100%,
      100% 239px;
    background-position:
      -4px 0,
      0 -4px;
  }
  .day {
    position: absolute;
    left: 0;
    right: 0;
  }
  .day-header {
    position: sticky;
    top: 0;
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 6px;
    background: var(--bg);
    margin-left: -4px;
    padding-left: 4px;
  }
  .day-header h3 {
    margin: 0;
    font-size: 14px;
    font-weight: 500;
  }
  .day-check {
    border: 0;
    background: transparent;
    padding: 0;
    width: 0;
    overflow: hidden;
    cursor: pointer;
    color: var(--fg-muted);
    opacity: 0;
    transition: opacity 0.15s;
  }
  .day-header:hover .day-check,
  .day-check:focus-visible,
  .day-check.show {
    width: 22px;
    opacity: 1;
  }
  .day-check.on {
    color: var(--primary);
  }
  .day-grid {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
  }
</style>
