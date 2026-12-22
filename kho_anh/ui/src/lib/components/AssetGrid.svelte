<script lang="ts">
  // Non-virtualized justified grid for bounded lists (search results, map selections).
  import { dialogs } from '../stores/dialogs.svelte';
  import { selection, type SelectionContext } from '../stores/selection.svelte';
  import { listNav, viewer } from '../stores/viewer.svelte';
  import { rowHeightFor, GAP } from '../timeline/model.svelte';
  import type { AssetSummary } from '../types';
  import { formatDayHeader } from '../utils/date';
  import { isTyping, tileInAdjacentRow } from '../utils/focus';
  import { aspectOf, justify } from '../utils/layout';
  import Tile from './Tile.svelte';

  let {
    assets,
    context = { kind: 'library' },
    rowHeight,
  }: { assets: AssetSummary[]; context?: SelectionContext; rowHeight?: number } = $props();

  let width = $state(0);
  let grid: HTMLDivElement | undefined = $state();
  /** Asset that owns the grid's tab stop; the first one until the keyboard moves it. */
  let focusId = $state<number | null>(null);
  const tabStop = $derived(focusId != null && assets.some((a) => a.id === focusId) ? focusId : (assets[0]?.id ?? null));

  const layout = $derived(
    justify(
      assets.map((a) => aspectOf(a.width, a.height)),
      width,
      rowHeight ?? rowHeightFor(width),
      GAP,
    ),
  );

  $effect(() => {
    selection.context = context;
  });

  function toggle(asset: AssetSummary, e: { shiftKey: boolean }) {
    if (e.shiftKey && selection.anchor != null) {
      const i = assets.findIndex((a) => a.id === selection.anchor);
      const j = assets.findIndex((a) => a.id === asset.id);
      if (i >= 0 && j >= 0) {
        selection.setMany(assets.slice(Math.min(i, j), Math.max(i, j) + 1), true);
        selection.anchor = asset.id;
        return;
      }
    }
    selection.toggle(asset);
  }

  function open(asset: AssetSummary) {
    viewer.open(asset, listNav(() => assets), context);
  }

  /** Arrow keys walk the grid from the focused tile. */
  function onGridKeydown(e: KeyboardEvent) {
    const el = e.target as HTMLElement;
    if (!grid || !el.dataset?.assetId || e.metaKey || e.ctrlKey || e.altKey) return;
    const i = assets.findIndex((a) => a.id === Number(el.dataset.assetId));
    let next: number | null = null;
    if (e.key === 'ArrowRight') next = assets[i + 1]?.id ?? null;
    else if (e.key === 'ArrowLeft') next = assets[i - 1]?.id ?? null;
    else if (e.key === 'ArrowDown') next = tileInAdjacentRow(grid, el, 1);
    else if (e.key === 'ArrowUp') next = tileInAdjacentRow(grid, el, -1);
    else return;
    e.preventDefault();
    if (next == null) return;
    focusId = next;
    const target = grid.querySelector<HTMLElement>(`[data-asset-id="${next}"]`);
    target?.focus();
    target?.scrollIntoView({ block: 'nearest' });
  }

  function onKeydown(e: KeyboardEvent) {
    if (viewer.asset || dialogs.anyOpen) return;
    if (isTyping(e.target)) return;
    if (e.key === 'Escape' && selection.size) selection.clear();
    else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      selection.setMany(assets, true);
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="grid" bind:this={grid} bind:clientWidth={width} style="height: {layout.height}px" onkeydown={onGridKeydown}>
  {#each assets as a, i (a.id)}
    {@const box = layout.boxes[i]}
    {#if box}
      <Tile
        asset={a}
        left={box.left}
        top={box.top}
        width={box.width}
        height={box.height}
        selected={selection.has(a.id)}
        selecting={selection.size > 0}
        focusable={a.id === tabStop}
        label={a.takenAt ? formatDayHeader(a.takenAt) : ''}
        ontoggle={toggle}
        onopen={open}
      />
    {/if}
  {/each}
</div>

<style>
  .grid {
    position: relative;
    width: 100%;
  }
</style>
