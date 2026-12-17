<script lang="ts">
  import { mdiCheckCircle, mdiCircleOutline } from '@mdi/js';
  import { untrack, type Snippet } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import Tile from '../components/Tile.svelte';
  import { t } from '../i18n';
  import { onChange } from '../stores/changes';
  import { dialogs } from '../stores/dialogs.svelte';
  import { selection, type SelectionContext } from '../stores/selection.svelte';
  import { viewer } from '../stores/viewer.svelte';
  import type { AssetSummary } from '../types';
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
            if (y + box.height >= from && y <= to) tiles.push(i);
          }
          days.push({ day: d, tiles });
        }
      }
      out.push({ bucket: b, days });
    }
    return out;
  });

  function toggle(asset: AssetSummary, e: MouseEvent | PointerEvent) {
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
  }

  function daySelected(d: DayGroup): boolean {
    return d.assets.length > 0 && d.assets.every((a) => selection.has(a.id));
  }

  function toggleDay(d: DayGroup) {
    selection.setMany(d.assets, !daySelected(d));
  }

  function onKeydown(e: KeyboardEvent) {
    if (viewer.asset || dialogs.anyOpen) return;
    const target = e.target as HTMLElement | null;
    if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)) return;
    if (e.key === 'Escape' && selection.size) {
      selection.clear();
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      selection.setMany(model.loadedAssets(), true);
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
      <div class="center"><div class="spinner"></div></div>
    {:else if model.status === 'error'}
      <div class="empty-state">
        <h2>{t.timeline.loadError}</h2>
        <p>{model.error}</p>
        <button class="btn" onclick={() => model.load()}>{t.common.retry}</button>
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
      <div
        class="grid"
        style="height: {model.totalHeight}px; margin-left: {PAD_LEFT}px; margin-right: {PAD_RIGHT}px"
      >
        {#each visible as v (v.bucket.key)}
          <section class="bucket" style="top: {v.bucket.top}px; height: {v.bucket.height}px">
            <h2 class="month" style="height: {MONTH_HEADER}px">{v.bucket.label}</h2>
            {#if !v.bucket.days}
              <div class="skeleton" style="top: {MONTH_HEADER}px; bottom: {BUCKET_GAP}px"></div>
            {/if}
            {#each v.days as vd (vd.day.key)}
              {@const allSelected = daySelected(vd.day)}
              <div class="day" style="top: {vd.day.top}px; height: {vd.day.height}px">
                <div class="day-header" style="height: {DAY_HEADER}px">
                  <button
                    class="day-check"
                    class:show={allSelected || selection.size > 0}
                    class:on={allSelected}
                    title={allSelected ? t.timeline.deselectDay : t.timeline.selectDay}
                    aria-label={allSelected ? t.timeline.deselectDay : t.timeline.selectDay}
                    onclick={() => toggleDay(vd.day)}
                  >
                    <Icon path={allSelected ? mdiCheckCircle : mdiCircleOutline} size={22} />
                  </button>
                  <span>{vd.day.label}</span>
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
  .center {
    display: grid;
    place-items: center;
    padding: 120px 0;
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
    font-size: 22px;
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
    font-size: 14px;
    font-weight: 500;
    background: var(--bg);
    margin-left: -4px;
    padding-left: 4px;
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
    transition:
      width 0.15s,
      opacity 0.15s;
  }
  .day-header:hover .day-check,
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
