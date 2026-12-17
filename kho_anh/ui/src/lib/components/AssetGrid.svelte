<script lang="ts">
  // Non-virtualized justified grid for bounded lists (search results, map selections).
  import { dialogs } from '../stores/dialogs.svelte';
  import { selection, type SelectionContext } from '../stores/selection.svelte';
  import { listNav, viewer } from '../stores/viewer.svelte';
  import { rowHeightFor, GAP } from '../timeline/model.svelte';
  import type { AssetSummary } from '../types';
  import { aspectOf, justify } from '../utils/layout';
  import Tile from './Tile.svelte';

  let {
    assets,
    context = { kind: 'library' },
    rowHeight,
  }: { assets: AssetSummary[]; context?: SelectionContext; rowHeight?: number } = $props();

  let width = $state(0);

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

  function toggle(asset: AssetSummary, e: MouseEvent | PointerEvent) {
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

  function onKeydown(e: KeyboardEvent) {
    if (viewer.asset || dialogs.anyOpen) return;
    const target = e.target as HTMLElement | null;
    if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA')) return;
    if (e.key === 'Escape' && selection.size) selection.clear();
    else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      selection.setMany(assets, true);
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="grid" bind:clientWidth={width} style="height: {layout.height}px">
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
