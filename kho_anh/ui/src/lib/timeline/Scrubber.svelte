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
</script>

<div
  class="scrubber"
  class:active={hoverY != null || dragging || scrolling}
  bind:clientHeight={height}
  role="slider"
  aria-label={currentLabel}
  aria-valuenow={Math.round(indicatorY)}
  aria-valuemin={0}
  aria-valuemax={height}
  tabindex="-1"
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
    top: 8px;
    bottom: 8px;
    right: 0;
    width: 64px;
    cursor: row-resize;
    touch-action: none;
    z-index: 5;
    user-select: none;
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
    margin-top: -2px;
    line-height: 1;
  }
  .dot {
    width: 4px;
    height: 4px;
    border-radius: 50%;
    background: var(--fg-subtle);
    opacity: 0.5;
    right: 18px;
  }
  .indicator,
  .hover {
    position: absolute;
    top: 0;
    right: 0;
    width: 40px;
    height: 2px;
    background: var(--primary);
    pointer-events: none;
  }
  .hover {
    background: var(--fg-muted);
    width: 52px;
  }
  .label {
    position: absolute;
    right: 100%;
    top: -14px;
    margin-right: 6px;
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
