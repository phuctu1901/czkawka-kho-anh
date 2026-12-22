<script lang="ts">
  import { mdiCheckboxBlankOutline, mdiCheckboxMarked, mdiClose, mdiFitToScreenOutline } from '@mdi/js';
  import { mediaUrl } from '../api';
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';
  import type { GroupAsset } from '../types';
  import { formatShortDate } from '../utils/date';
  import { trapFocus } from '../utils/focus';
  import { formatBytes } from '../utils/format';
  import { ZoomState } from '../viewer/zoom.svelte';
  import PathText from './PathText.svelte';
  import { similarityPercent } from './similarity';

  type Asset = GroupAsset & { distance?: number };

  /** Two assets of one group side by side; zoom and pan are shared by both panes. */
  let {
    assets,
    suggestedKeepId,
    isTicked,
    ontoggle,
    onclose,
  }: {
    assets: Asset[];
    suggestedKeepId: number;
    isTicked: (id: number) => boolean;
    ontoggle: (asset: Asset) => void;
    onclose: () => void;
  } = $props();

  /** `null` = the default pair: the suggested keep on the left, the first other asset on the right. */
  let leftId = $state<number | null>(null);
  let rightId = $state<number | null>(null);

  // A trashed asset disappears from the group while the comparison is open.
  const left = $derived<Asset | undefined>(
    assets.find((a) => a.id === leftId) ?? assets.find((a) => a.id === suggestedKeepId) ?? assets[0],
  );
  const right = $derived(
    assets.find((a) => a.id === rightId && a.id !== left?.id) ?? assets.find((a) => a.id !== left?.id),
  );

  const zoom = new ZoomState();
  let stageW = $state(0);
  let stageH = $state(0);
  let drag: { x: number; y: number } | null = null;

  $effect(() => {
    zoom.stageW = zoom.contentW = stageW;
    zoom.stageH = zoom.contentH = stageH;
    zoom.clamp();
  });

  $effect(() => {
    if (!right) onclose();
  });

  function point(e: MouseEvent): [number, number] {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return [e.clientX - r.left - r.width / 2, e.clientY - r.top - r.height / 2];
  }

  function onWheel(e: WheelEvent) {
    e.preventDefault();
    const [px, py] = point(e);
    zoom.zoomAt(zoom.scale * Math.exp(-e.deltaY * (e.ctrlKey ? 0.02 : 0.004)), px, py);
  }

  function onDblClick(e: MouseEvent) {
    if (zoom.zoomed) zoom.reset();
    else zoom.zoomAt(3, ...point(e));
  }

  function onPointerDown(e: PointerEvent) {
    if (e.button !== 0 || !zoom.zoomed) return;
    drag = { x: e.clientX, y: e.clientY };
    zoom.live = true;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    if (!drag) return;
    zoom.panBy(e.clientX - drag.x, e.clientY - drag.y);
    drag = { x: e.clientX, y: e.clientY };
  }

  function onPointerUp() {
    drag = null;
    zoom.live = false;
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet pane(asset: Asset, other: Asset, label: string, pick: (id: number) => void, first: boolean)}
  {@const ticked = isTicked(asset.id)}
  <section class="pane" aria-label={label}>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="stage"
      class:zoomed={zoom.zoomed}
      onwheel={onWheel}
      ondblclick={onDblClick}
      onpointerdown={onPointerDown}
      onpointermove={onPointerMove}
      onpointerup={onPointerUp}
      onpointercancel={onPointerUp}
    >
      {#if first}
        <div class="measure" bind:clientWidth={stageW} bind:clientHeight={stageH}></div>
      {/if}
      {#key asset.id}
        <img
          src={mediaUrl('preview', asset.id)}
          alt={asset.fileName}
          draggable="false"
          class:live={zoom.live}
          style="transform: {zoom.transform}"
        />
      {/key}
    </div>
    <div class="info">
      <div class="info-main">
        <div class="name">{asset.fileName}</div>
        <PathText path={asset.path} />
        <div class="meta">
          <span>{asset.width > 0 && asset.height > 0 ? `${asset.width} × ${asset.height}` : t.cleanup.noDims}</span>
          <span>{formatBytes(asset.size)}</span>
          <span>{asset.takenAt ? formatShortDate(asset.takenAt) : t.cleanup.noDate}</span>
          {#if asset.inAlbums > 0}<span>{t.cleanup.inAlbums(asset.inAlbums)}</span>{/if}
          {#if asset.distance != null && !(asset.id === suggestedKeepId && asset.distance === 0)}
            <span>{t.cleanup.similarTo(similarityPercent(asset.distance))}</span>
          {/if}
        </div>
      </div>
      <button class="mark" class:ticked role="checkbox" aria-checked={ticked} onclick={() => ontoggle(asset)}>
        <Icon path={ticked ? mdiCheckboxMarked : mdiCheckboxBlankOutline} size={22} />
        {ticked ? t.cleanup.willTrash : asset.id === suggestedKeepId ? t.cleanup.keepSuggested : t.cleanup.keep}
      </button>
    </div>
    {#if assets.length > 2}
      <div class="strip scroll-thin">
        {#each assets as a (a.id)}
          <button
            class="chip"
            class:on={a.id === asset.id}
            disabled={a.id === other.id}
            title={a.fileName}
            aria-label={a.fileName}
            aria-pressed={a.id === asset.id}
            onclick={() => pick(a.id)}
          >
            <img src={mediaUrl('thumb', a.id)} alt="" draggable="false" />
          </button>
        {/each}
      </div>
    {/if}
  </section>
{/snippet}

{#if left && right}
  <div
    class="compare force-dark"
    role="dialog"
    aria-modal="true"
    aria-label={t.cleanup.compareTitle}
    tabindex="-1"
    use:trapFocus
  >
    <header>
      <h2>{t.cleanup.compareTitle}</h2>
      <span class="hint">{t.cleanup.compareHint}</span>
      <button class="icon-btn" title={t.cleanup.resetZoom} aria-label={t.cleanup.resetZoom} disabled={!zoom.zoomed} onclick={() => zoom.reset()}>
        <Icon path={mdiFitToScreenOutline} />
      </button>
      <button class="icon-btn" title={`${t.common.close} (Esc)`} aria-label={t.common.close} onclick={onclose}>
        <Icon path={mdiClose} />
      </button>
    </header>
    <div class="panes">
      {@render pane(left, right, t.cleanup.compareLeft, (id) => (leftId = id), true)}
      {@render pane(right, left, t.cleanup.compareRight, (id) => (rightId = id), false)}
    </div>
  </div>
{/if}

<style>
  .compare {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: flex;
    flex-direction: column;
    background: #0b0b0d;
    color: #e8e8ec;
    outline: none;
  }
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 56px;
    padding: 0 12px 0 20px;
    flex: none;
  }
  h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }
  .hint {
    flex: 1;
    min-width: 0;
    font-size: 13px;
    color: #a6a8b3;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .icon-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.12);
  }
  .panes {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 2px;
  }
  .pane {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: #151517;
  }
  .stage {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: hidden;
    background: #000;
    touch-action: none;
  }
  .stage.zoomed {
    cursor: grab;
  }
  .measure {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .stage img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    display: block;
    transition: transform 0.12s ease-out;
  }
  .stage img.live {
    transition: none;
  }
  .info {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 14px;
    flex: none;
    /* PathText colours follow the dark pane. */
    --fg-muted: #a6a8b3;
  }
  .info-main {
    flex: 1;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 12px;
    margin-top: 2px;
    font-size: 13px;
    color: #a6a8b3;
    font-variant-numeric: tabular-nums;
  }
  .mark {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 36px;
    padding: 0 14px 0 10px;
    border-radius: 999px;
    border: 0;
    background: #2e7d32;
    color: #fff;
    font-weight: 600;
    cursor: pointer;
    white-space: nowrap;
    flex: none;
  }
  .mark.ticked {
    background: #c62828;
  }
  .strip {
    display: flex;
    gap: 6px;
    padding: 0 14px 10px;
    overflow-x: auto;
    flex: none;
  }
  .chip {
    width: 52px;
    height: 52px;
    padding: 0;
    flex: none;
    border-radius: 8px;
    border: 2px solid transparent;
    overflow: hidden;
    background: #26272b;
    cursor: pointer;
  }
  .chip.on {
    border-color: #accbfa;
  }
  .chip:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .chip img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
</style>
