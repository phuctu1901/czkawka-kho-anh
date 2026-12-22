<script lang="ts">
  import { t } from '../i18n';
  import type { TimelineModel } from './model.svelte';

  let {
    model,
    viewTop,
    viewHeight,
    scrolling,
    onseek,
  }: {
    model: TimelineModel;
    viewTop: number;
    viewHeight: number;
    scrolling: boolean;
    onseek: (y: number) => void;
  } = $props();

  let height = $state(0);
  let hoverY = $state<number | null>(null);
  let dragging = $state(false);

  interface Marker {
    y: number;
    year?: number;
  }

  const markers = $derived.by(() => {
    void model.rev;
    const total = model.totalHeight;
    const out: Marker[] = [];
    if (!total || !height) return out;
    let lastLabel = -Infinity;
    let lastDot = -Infinity;
    let prevYear: number | null = -1;
    for (const b of model.buckets) {
      const y = (b.top / total) * height;
      if (b.year !== prevYear && b.year != null && y - lastLabel >= 24) {
        // A dot right above a year label reads as part of it.
        if (out.length && !out[out.length - 1].year && y - out[out.length - 1].y < 12) out.pop();
        out.push({ y, year: b.year });
        lastLabel = y;
        lastDot = y;
      } else if (y - lastDot >= 8 && y - lastLabel >= 12) {
        out.push({ y });
        lastDot = y;
      }
      prevYear = b.year;
    }
    return out;
  });

  const indicatorY = $derived.by(() => {
    const total = model.totalHeight;
    if (!total || !height) return 0;
    const maxTop = Math.max(1, total - viewHeight);
    // Map the scroll range onto the full scrubber so the bottom is reachable.
    return Math.min(height, Math.max(0, (viewTop / maxTop) * height));
  });

  function yToContent(y: number): number {
    const maxTop = Math.max(0, model.totalHeight - viewHeight);
    return Math.min(maxTop, Math.max(0, (y / height) * maxTop));
  }

  function labelAt(contentY: number): string {
    void model.rev;
    const b = model.buckets[model.bucketIndexAt(contentY + viewHeight * 0.1)];
    if (!b) return '';
    if (b.key === 'undated') return t.timeline.undated;
    return t.date.month(b.month!, b.year!);
  }

  const hoverLabel = $derived(hoverY != null ? labelAt(yToContent(hoverY)) : '');
  const currentLabel = $derived(labelAt(viewTop));

  function localY(e: PointerEvent): number {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return Math.min(height, Math.max(0, e.clientY - rect.top));
  }

  function onDown(e: PointerEvent) {
    if (e.button !== 0) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragging = true;
    onseek(yToContent(localY(e)));
  }

  function onMove(e: PointerEvent) {
    const y = localY(e);
    hoverY = y;
    if (dragging) onseek(yToContent(y));
  }

  function onUp(e: PointerEvent) {
    dragging = false;
    (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
  }

  const currentIndex = $derived.by(() => {
    void model.rev;
    return model.bucketIndexAt(viewTop + viewHeight * 0.1);
  });

  /** Keyboard: arrows step by month, Page Up/Down by year, Home/End to either end. */
  function onKeydown(e: KeyboardEvent) {
    const list = model.buckets;
    let i = currentIndex;
    if (e.key === 'ArrowDown') i++;
    else if (e.key === 'ArrowUp') i--;
    else if (e.key === 'Home') i = 0;
    else if (e.key === 'End') i = list.length - 1;
    else if (e.key === 'PageDown' || e.key === 'PageUp') {
      const dir = e.key === 'PageDown' ? 1 : -1;
      const year = list[i]?.year;
      while (list[i + dir] && list[i]?.year === year) i += dir;
    } else return;
    e.preventDefault();
    const target = list[Math.min(list.length - 1, Math.max(0, i))];
    if (target) onseek(target.top);
  }
</script>

<div
  class="scrubber"
  class:active={hoverY != null || dragging || scrolling}
  bind:clientHeight={height}
  role="slider"
  aria-label={t.timeline.scrubber}
  aria-orientation="vertical"
  aria-valuenow={currentIndex}
  aria-valuemin={0}
  aria-valuemax={Math.max(0, model.buckets.length - 1)}
  aria-valuetext={currentLabel}
  tabindex="0"
  onkeydown={onKeydown}
  onpointerdown={onDown}
  onpointermove={onMove}
  onpointerup={onUp}
  onpointercancel={onUp}
  onpointerleave={() => !dragging && (hoverY = null)}
>
  {#each markers as m (m.y)}
    {#if m.year}
      <span class="year" style="transform: translateY({m.y}px)">{m.year}</span>
    {:else}
      <span class="dot" style="transform: translateY({m.y}px)"></span>
    {/if}
  {/each}

  <div class="indicator" style="transform: translateY({indicatorY}px)">
    {#if (scrolling || dragging) && hoverY == null}
      <span class="label">{currentLabel}</span>
    {/if}
  </div>

  {#if hoverY != null}
    <div class="hover" style="transform: translateY({hoverY}px)">
      <span class="label">{hoverLabel}</span>
    </div>
  {/if}
</div>

<style>
  .scrubber {
    position: absolute;
    top: 12px;
    bottom: 12px;
    right: 0;
    width: 64px;
    cursor: row-resize;
    touch-action: none;
    z-index: 5;
    user-select: none;
  }
  .scrubber:focus-visible {
    outline-offset: -2px;
    border-radius: 8px;
  }
  .year,
  .dot {
    position: absolute;
    top: 0;
    right: 12px;
    will-change: transform;
  }
  .year {
    font-size: 11px;
    font-weight: 600;
    color: var(--fg-muted);
    margin-top: -5px;
    line-height: 1;
    font-variant-numeric: tabular-nums;
  }
  .dot {
    width: 4px;
    height: 4px;
    border-radius: 50%;
    background: var(--fg-subtle);
    opacity: 0.5;
    right: 24px;
    margin-top: -2px;
  }
  .indicator,
  .hover {
    position: absolute;
    top: 0;
    right: 0;
    width: 8px;
    height: 3px;
    margin-top: -1px;
    border-radius: 2px 0 0 2px;
    background: var(--primary);
    pointer-events: none;
  }
  .hover {
    background: var(--fg-muted);
  }
  .label {
    position: absolute;
    right: 100%;
    top: -14px;
    margin-right: 48px;
    white-space: nowrap;
    background: var(--bg-elevated);
    color: var(--fg);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 4px 10px;
    font-size: 12px;
    font-weight: 600;
    box-shadow: var(--shadow);
  }
</style>
