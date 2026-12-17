<script lang="ts">
  import {
    mdiAlertCircleOutline,
    mdiCheckCircle,
    mdiCircleOutline,
    mdiCloudOffOutline,
    mdiHeart,
    mdiMotionPlayOutline,
    mdiPlay,
  } from '@mdi/js';
  import { mediaUrl } from '../api';
  import { t } from '../i18n';
  import type { AssetSummary } from '../types';
  import { formatDuration } from '../utils/format';
  import Icon from './Icon.svelte';

  let {
    asset,
    left,
    top,
    width,
    height,
    selected,
    selecting,
    ontoggle,
    onopen,
  }: {
    asset: AssetSummary;
    left: number;
    top: number;
    width: number;
    height: number;
    selected: boolean;
    selecting: boolean;
    ontoggle: (asset: AssetSummary, e: MouseEvent | PointerEvent) => void;
    onopen: (asset: AssetSummary) => void;
  } = $props();

  let failed = $state(false);
  let hovering = $state(false);
  let playPreview = $state(false);
  let hoverTimer: ReturnType<typeof setTimeout> | undefined;
  let pressTimer: ReturnType<typeof setTimeout> | undefined;
  let suppressClick = false;

  const previewVideoId = $derived(
    asset.kind === 'video' ? asset.id : (asset.livePhotoVideoId ?? null),
  );

  function onEnter() {
    hovering = true;
    if (previewVideoId != null && !asset.offline && !asset.broken) {
      hoverTimer = setTimeout(() => (playPreview = true), 300);
    }
  }

  function onLeave() {
    hovering = false;
    playPreview = false;
    clearTimeout(hoverTimer);
    clearTimeout(pressTimer);
  }

  function onPointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    suppressClick = false;
    clearTimeout(pressTimer);
    pressTimer = setTimeout(() => {
      suppressClick = true;
      ontoggle(asset, e);
    }, 500);
  }

  function onPointerUp() {
    clearTimeout(pressTimer);
  }

  function onClick(e: MouseEvent) {
    if (suppressClick) {
      suppressClick = false;
      return;
    }
    if (selecting || e.shiftKey || e.metaKey || e.ctrlKey) ontoggle(asset, e);
    else onopen(asset);
  }

  function onCheck(e: MouseEvent) {
    e.stopPropagation();
    ontoggle(asset, e);
  }
</script>

<div
  class="tile"
  class:selected
  class:selecting
  style="transform: translate({left}px, {top}px); width: {width}px; height: {height}px"
  role="button"
  tabindex="-1"
  aria-pressed={selected}
  onpointerenter={onEnter}
  onpointerleave={onLeave}
  onpointerdown={onPointerDown}
  onpointerup={onPointerUp}
  onpointercancel={onPointerUp}
  onclick={onClick}
  onkeydown={(e) => e.key === 'Enter' && onopen(asset)}
>
  <div class="media">
    {#if !failed && !asset.broken}
      <img
        src={mediaUrl('thumb', asset.id)}
        alt=""
        loading="lazy"
        decoding="async"
        draggable="false"
        onerror={() => (failed = true)}
      />
    {:else}
      <div class="placeholder">
        <Icon path={mdiAlertCircleOutline} size={28} />
      </div>
    {/if}
    {#if playPreview && previewVideoId != null}
      <!-- svelte-ignore a11y_media_has_caption -->
      <video src={mediaUrl('original', previewVideoId)} muted autoplay loop playsinline></video>
    {/if}
  </div>

  <div class="shade" class:show={hovering || selecting}></div>

  <button
    class="check"
    class:show={hovering || selecting || selected}
    title={t.tile.select}
    aria-label={t.tile.select}
    onclick={onCheck}
    onpointerdown={(e) => e.stopPropagation()}
  >
    <Icon path={selected ? mdiCheckCircle : mdiCircleOutline} size={24} />
  </button>

  <div class="badges-top">
    {#if asset.kind === 'video'}
      <span class="badge">{formatDuration(asset.durationMs)}<Icon path={mdiPlay} size={18} /></span>
    {:else if asset.livePhotoVideoId != null}
      <span class="badge" title={t.tile.livePhoto}><Icon path={mdiMotionPlayOutline} size={18} /></span>
    {/if}
  </div>

  <div class="badges-bottom">
    {#if asset.favorite}
      <span class="badge" title={t.tile.favorite}><Icon path={mdiHeart} size={18} /></span>
    {/if}
    {#if asset.offline}
      <span class="badge warn" title={t.tile.offline}><Icon path={mdiCloudOffOutline} size={18} /></span>
    {:else if asset.broken}
      <span class="badge warn" title={t.tile.broken}><Icon path={mdiAlertCircleOutline} size={18} /></span>
    {/if}
  </div>
</div>

<style>
  .tile {
    position: absolute;
    left: 0;
    top: 0;
    cursor: pointer;
    contain: strict;
    content-visibility: auto;
    outline: none;
  }
  .media {
    position: absolute;
    inset: 0;
    background: var(--tile-bg);
    overflow: hidden;
    transition:
      transform 0.15s ease,
      border-radius 0.15s ease;
  }
  .selected .media {
    transform: scale(0.86);
    border-radius: 12px;
  }
  img,
  video {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  video {
    position: absolute;
    inset: 0;
  }
  .placeholder {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    color: var(--fg-subtle);
  }
  .shade {
    position: absolute;
    inset: 0;
    pointer-events: none;
    background: linear-gradient(to bottom, rgba(0, 0, 0, 0.35), transparent 35%);
    opacity: 0;
    transition: opacity 0.15s;
  }
  .shade.show {
    opacity: 1;
  }
  .selected .shade {
    opacity: 0;
  }
  .check {
    position: absolute;
    left: 6px;
    top: 6px;
    padding: 0;
    border: 0;
    background: transparent;
    color: rgba(255, 255, 255, 0.9);
    cursor: pointer;
    opacity: 0;
    transition: opacity 0.15s;
    filter: drop-shadow(0 1px 2px rgba(0, 0, 0, 0.5));
  }
  .check.show {
    opacity: 1;
  }
  .selected .check {
    color: var(--primary);
    background: #fff;
    border-radius: 50%;
    filter: none;
  }
  .badges-top {
    position: absolute;
    right: 6px;
    top: 6px;
    display: flex;
    gap: 4px;
    pointer-events: none;
  }
  .badges-bottom {
    position: absolute;
    left: 6px;
    bottom: 6px;
    display: flex;
    gap: 4px;
    pointer-events: none;
  }
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    color: #fff;
    font-size: 12px;
    font-weight: 600;
    text-shadow: 0 1px 2px rgba(0, 0, 0, 0.6);
    filter: drop-shadow(0 1px 2px rgba(0, 0, 0, 0.5));
  }
  .badge.warn {
    color: #ffcc80;
  }
</style>
