<script lang="ts">
  import {
    mdiAlertCircleOutline,
    mdiArrowLeft,
    mdiChevronLeft,
    mdiChevronRight,
    mdiDeleteForeverOutline,
    mdiDeleteOutline,
    mdiFolderSearchOutline,
    mdiHarddiskRemove,
    mdiHeart,
    mdiHeartOutline,
    mdiHistory,
    mdiInformationOutline,
    mdiMagnifyMinusOutline,
    mdiMagnifyPlusOutline,
    mdiMotionPauseOutline,
    mdiMotionPlayOutline,
    mdiPlus,
  } from '@mdi/js';
  import { untrack } from 'svelte';
  import * as actions from '../actions';
  import { api, errorMessage, mediaUrl } from '../api';
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';
  import { onChange } from '../stores/changes';
  import { dialogs } from '../stores/dialogs.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { viewer } from '../stores/viewer.svelte';
  import type { AssetDetail, AssetSummary } from '../types';
  import { formatDateTime } from '../utils/date';
  import { isTyping, trapFocus } from '../utils/focus';
  import InfoPanel from './InfoPanel.svelte';
  import { ZoomState } from './zoom.svelte';

  /** Formats the webview decodes directly: load the original right away. */
  const NATIVE = new Set(['jpg', 'jpeg', 'png', 'gif', 'webp', 'avif', 'bmp']);
  /** Heavy but decodable in WKWebView on macOS: switch to the original only once zoomed in. */
  const ON_ZOOM = new Set(['heic', 'heif', 'tif', 'tiff']);
  const INFO_KEY = 'kho-anh.viewer.info';

  const asset = $derived(viewer.asset!);
  const ctx = $derived(viewer.context);

  let detail = $state<AssetDetail | null>(null);
  let showInfo = $state(localStorage.getItem(INFO_KEY) === '1');
  let fullSrc = $state<string | null>(null);
  let fullLoaded = $state(false);
  let fullFailed = $state(false);
  let originalLoading = false;
  let livePlaying = $state(false);
  let prev = $state<AssetSummary | null>(null);
  let next = $state<AssetSummary | null>(null);
  let navToken = 0;
  let busy = $state(false);
  let videoEl: HTMLVideoElement | undefined = $state();
  let stage: HTMLDivElement | undefined = $state();
  let natural = $state<{ w: number; h: number } | null>(null);
  const detailCache = new Map<number, AssetDetail>();

  const zoom = new ZoomState();

  const ext = $derived(detail?.fileName.split('.').pop()?.toLowerCase() ?? '');
  const when = $derived(formatDateTime(asset.takenAt));

  // ---- per-asset loading ----
  $effect(() => {
    const a = asset;
    untrack(() => showAsset(a));
  });

  function showAsset(a: AssetSummary) {
    const token = ++navToken;
    zoom.reset();
    livePlaying = false;
    fullLoaded = false;
    fullFailed = false;
    originalLoading = false;
    natural = null;
    fullSrc = a.kind === 'image' ? mediaUrl('preview', a.id) : null;
    const cached = detailCache.get(a.id);
    detail = cached ?? null;
    prev = null;
    next = null;

    if (!cached) {
      api
        .assetDetail(a.id)
        .then((d) => {
          detailCache.set(a.id, d);
          if (token === navToken) detail = d;
        })
        .catch((e) => token === navToken && toasts.error(errorMessage(e)));
    }
    const nav = viewer.nav;
    if (nav) {
      nav.neighbor(a.id, -1).then((p) => token === navToken && (prev = p)).catch(() => {});
      nav.neighbor(a.id, 1).then((n) => {
        if (token !== navToken) return;
        next = n;
        if (n && n.kind === 'image') new Image().src = mediaUrl('preview', n.id);
      }).catch(() => {});
    }
  }

  // Upgrade to the original when the format is cheap to decode, or once zoomed for HEIC/TIFF.
  $effect(() => {
    if (asset.kind !== 'image' || !detail || detail.id !== asset.id || asset.offline) return;
    if (NATIVE.has(ext) || (ON_ZOOM.has(ext) && zoom.zoomed)) loadOriginal(asset.id);
  });

  function loadOriginal(id: number) {
    if (originalLoading) return;
    originalLoading = true;
    const token = navToken;
    const img = new Image();
    img.src = mediaUrl('original', id);
    img
      .decode()
      .then(() => {
        if (token !== navToken) return;
        fullSrc = img.src;
        fullLoaded = true;
        fullFailed = false;
      })
      .catch(() => {
        /* keep the preview */
      });
  }

  // Keep the viewer in sync with changes made elsewhere (e.g. selection bar).
  $effect(() =>
    onChange((c) => {
      if (c.type === 'favorite' && c.ids.includes(asset.id)) {
        viewer.asset = { ...asset, favorite: c.favorite };
        if (detail) detail = { ...detail, favorite: c.favorite };
      }
      if (c.type === 'album-added' || c.type === 'album-removed') {
        detailCache.delete(asset.id);
        api.assetDetail(asset.id).then((d) => {
          detailCache.set(d.id, d);
          if (d.id === asset.id) detail = d;
        }).catch(() => {});
      }
    }),
  );

  // ---- navigation ----
  async function go(dir: 1 | -1) {
    const target = dir === 1 ? next : prev;
    if (target) {
      viewer.asset = target;
      return;
    }
    const n = await viewer.nav?.neighbor(asset.id, dir);
    if (n) viewer.asset = n;
  }

  function close() {
    viewer.close();
  }

  function toggleInfo() {
    showInfo = !showInfo;
    localStorage.setItem(INFO_KEY, showInfo ? '1' : '0');
  }

  async function withBusy(fn: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    try {
      await fn();
    } finally {
      busy = false;
    }
  }

  function toggleFavorite() {
    void withBusy(() => actions.setFavorite([asset.id], !asset.favorite));
  }

  /** Remove the current asset from this view, then move on to a neighbour (or close). */
  async function removeAndAdvance(remove: () => Promise<boolean>) {
    const id = asset.id;
    const after = next ?? prev ?? (await viewer.nav?.neighbor(id, 1)) ?? (await viewer.nav?.neighbor(id, -1));
    if (!(await remove())) return;
    detailCache.delete(id);
    if (after) viewer.asset = after;
    else close();
  }

  function trash() {
    void withBusy(() => removeAndAdvance(() => actions.trash([asset.id])));
  }
  function restore() {
    void withBusy(() => removeAndAdvance(() => actions.restore([asset.id])));
  }
  function deleteForever() {
    void withBusy(() => removeAndAdvance(() => actions.emptyTrash([asset.id], 1)));
  }
  function addToAlbum() {
    void withBusy(() => actions.addToAlbum([asset.id]));
  }

  function toggleLive() {
    livePlaying = !livePlaying;
  }

  // ---- keyboard ----
  function onKeydown(e: KeyboardEvent) {
    if (dialogs.anyOpen || isTyping(e.target)) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    // Space on a focused button or the video controls belongs to that control.
    const onControl = e.target instanceof HTMLElement && !!e.target.closest('button, a, video');
    if (e.key === ' ' && onControl) return;
    switch (e.key) {
      case 'ArrowLeft':
        e.preventDefault();
        void go(-1);
        break;
      case 'ArrowRight':
        e.preventDefault();
        void go(1);
        break;
      case 'Escape':
        e.preventDefault();
        if (zoom.zoomed) zoom.reset();
        else close();
        break;
      case 'f':
      case 'F':
        if (ctx.kind !== 'trash') toggleFavorite();
        break;
      case 'i':
      case 'I':
        toggleInfo();
        break;
      case '+':
      case '=':
        if (asset.kind === 'image') zoomButton(1.6);
        break;
      case '-':
        if (asset.kind === 'image') zoomButton(1 / 1.6);
        break;
      case '0':
        zoom.reset();
        break;
      case 'Delete':
      case 'Backspace':
        e.preventDefault();
        if (ctx.kind === 'trash') deleteForever();
        else trash();
        break;
      case ' ':
        e.preventDefault();
        if (asset.kind === 'video' && videoEl) {
          if (videoEl.paused) void videoEl.play();
          else videoEl.pause();
        } else if (asset.livePhotoVideoId != null) toggleLive();
        break;
    }
  }

  // ---- zoom & pan ----
  $effect(() => {
    const el = stage;
    if (!el) return;
    const ro = new ResizeObserver(() => updateGeometry());
    ro.observe(el);

    const rel = (clientX: number, clientY: number) => {
      const r = el.getBoundingClientRect();
      return [clientX - r.left - r.width / 2, clientY - r.top - r.height / 2] as const;
    };

    const onWheel = (e: WheelEvent) => {
      if (asset.kind !== 'image') return;
      e.preventDefault();
      const [px, py] = rel(e.clientX, e.clientY);
      // ctrlKey = trackpad pinch in Chromium; plain wheel zooms like Immich.
      const factor = Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.002));
      zoom.zoomAt(zoom.scale * factor, px, py);
    };

    // WebKit (WKWebView on macOS) trackpad pinch.
    let gestureStart = 1;
    const onGestureStart = (e: Event) => {
      e.preventDefault();
      gestureStart = zoom.scale;
      zoom.live = true;
    };
    const onGestureChange = (e: Event) => {
      e.preventDefault();
      const ge = e as Event & { scale: number; clientX: number; clientY: number };
      const [px, py] = rel(ge.clientX, ge.clientY);
      zoom.zoomAt(gestureStart * ge.scale, px, py);
    };
    const onGestureEnd = (e: Event) => {
      e.preventDefault();
      zoom.live = false;
    };

    el.addEventListener('wheel', onWheel, { passive: false });
    el.addEventListener('gesturestart', onGestureStart);
    el.addEventListener('gesturechange', onGestureChange);
    el.addEventListener('gestureend', onGestureEnd);
    return () => {
      ro.disconnect();
      el.removeEventListener('wheel', onWheel);
      el.removeEventListener('gesturestart', onGestureStart);
      el.removeEventListener('gesturechange', onGestureChange);
      el.removeEventListener('gestureend', onGestureEnd);
    };
  });

  function updateGeometry() {
    if (!stage) return;
    const sw = stage.clientWidth;
    const sh = stage.clientHeight;
    const w = natural?.w || asset.width || 1;
    const h = natural?.h || asset.height || 1;
    const fit = Math.min(sw / w, sh / h);
    zoom.stageW = sw;
    zoom.stageH = sh;
    zoom.contentW = w * fit;
    zoom.contentH = h * fit;
    zoom.clamp();
  }

  $effect(() => {
    void natural;
    void asset;
    untrack(updateGeometry);
  });

  const pointers = new Map<number, { x: number; y: number }>();
  let pinchStart: { dist: number; scale: number } | null = null;
  let swipe: { x: number; y: number; dx: number } | null = null;
  let swipeDx = $state(0);

  function onPointerDown(e: PointerEvent) {
    if (asset.kind !== 'image' || e.button !== 0) return;
    stage?.setPointerCapture(e.pointerId);
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    zoom.live = true;
    if (pointers.size === 2) {
      const [a, b] = [...pointers.values()];
      pinchStart = { dist: Math.hypot(a.x - b.x, a.y - b.y), scale: zoom.scale };
      swipe = null;
    } else if (!zoom.zoomed) {
      swipe = { x: e.clientX, y: e.clientY, dx: 0 };
    }
  }

  function onPointerMove(e: PointerEvent) {
    const p = pointers.get(e.pointerId);
    if (!p) return;
    const dx = e.clientX - p.x;
    const dy = e.clientY - p.y;
    p.x = e.clientX;
    p.y = e.clientY;
    if (pointers.size === 2 && pinchStart && stage) {
      const [a, b] = [...pointers.values()];
      const dist = Math.hypot(a.x - b.x, a.y - b.y);
      const r = stage.getBoundingClientRect();
      const mx = (a.x + b.x) / 2 - r.left - r.width / 2;
      const my = (a.y + b.y) / 2 - r.top - r.height / 2;
      zoom.zoomAt(pinchStart.scale * (dist / pinchStart.dist), mx, my);
    } else if (zoom.zoomed) {
      zoom.panBy(dx, dy);
    } else if (swipe) {
      swipe.dx = e.clientX - swipe.x;
      swipeDx = Math.abs(swipe.dx) > Math.abs(e.clientY - swipe.y) ? swipe.dx : 0;
    }
  }

  function onPointerUp(e: PointerEvent) {
    pointers.delete(e.pointerId);
    if (pointers.size < 2) pinchStart = null;
    if (pointers.size === 0) {
      zoom.live = false;
      if (swipe && Math.abs(swipeDx) > 80) void go(swipeDx > 0 ? -1 : 1);
      swipe = null;
      swipeDx = 0;
    }
  }

  function onDblClick(e: MouseEvent) {
    if (asset.kind !== 'image' || !stage) return;
    const r = stage.getBoundingClientRect();
    if (zoom.zoomed) zoom.reset();
    else zoom.zoomAt(2.5, e.clientX - r.left - r.width / 2, e.clientY - r.top - r.height / 2);
  }

  function zoomButton(factor: number) {
    if (factor < 1 && zoom.scale * factor <= 1.01) zoom.reset();
    else zoom.zoomAt(zoom.scale * factor, 0, 0);
  }
</script>

<svelte:window onkeydown={onKeydown} />

<!-- Always dark, whatever the app theme: the photo is the only bright thing on screen. -->
<div
  class="viewer force-dark"
  role="dialog"
  aria-modal="true"
  aria-label={detail?.fileName || t.viewer.label}
  tabindex="-1"
  use:trapFocus
>
  <div class="main">
    <div class="bar">
      <button class="icon-btn" aria-label={t.viewer.close} title={`${t.viewer.close} (Esc)`} onclick={close}>
        <Icon path={mdiArrowLeft} />
      </button>
      <div class="caption">
        {#if when}
          <span class="when">{when.date}</span>
          <span class="time">{when.time}</span>
        {:else}
          <span class="when">{t.info.noDate}</span>
        {/if}
      </div>
      <div class="bar-right">
        {#if asset.kind === 'image'}
          <button class="icon-btn" title={`${t.viewer.zoomOut} (−)`} aria-label={t.viewer.zoomOut} disabled={!zoom.zoomed} onclick={() => zoomButton(1 / 1.6)}>
            <Icon path={mdiMagnifyMinusOutline} />
          </button>
          <button class="icon-btn" title={`${t.viewer.zoomIn} (+)`} aria-label={t.viewer.zoomIn} onclick={() => zoomButton(1.6)}>
            <Icon path={mdiMagnifyPlusOutline} />
          </button>
          <span class="sep"></span>
        {/if}
        {#if asset.livePhotoVideoId != null}
          <button
            class="icon-btn"
            class:on={livePlaying}
            title={`${livePlaying ? t.viewer.stopLive : t.viewer.playLive} (${t.viewer.spaceKey})`}
            aria-label={livePlaying ? t.viewer.stopLive : t.viewer.playLive}
            onclick={toggleLive}
          >
            <Icon path={livePlaying ? mdiMotionPauseOutline : mdiMotionPlayOutline} />
          </button>
        {/if}
        {#if ctx.kind !== 'trash'}
          <button
            class="icon-btn"
            class:fav={asset.favorite}
            title={`${asset.favorite ? t.viewer.unfavorite : t.viewer.favorite} (F)`}
            aria-label={asset.favorite ? t.viewer.unfavorite : t.viewer.favorite}
            aria-pressed={asset.favorite}
            disabled={busy}
            onclick={toggleFavorite}
          >
            <Icon path={asset.favorite ? mdiHeart : mdiHeartOutline} />
          </button>
          <button class="icon-btn" title={t.viewer.addToAlbum} aria-label={t.viewer.addToAlbum} disabled={busy} onclick={addToAlbum}>
            <Icon path={mdiPlus} />
          </button>
        {/if}
        <button
          class="icon-btn"
          class:on={showInfo}
          title={`${t.viewer.info} (I)`}
          aria-label={t.viewer.info}
          aria-pressed={showInfo}
          onclick={toggleInfo}
        >
          <Icon path={mdiInformationOutline} />
        </button>
        <button
          class="icon-btn"
          title={asset.offline ? t.viewer.revealOffline : t.viewer.reveal}
          aria-label={t.viewer.reveal}
          disabled={asset.offline}
          onclick={() => actions.revealInFinder(asset.id)}
        >
          <Icon path={mdiFolderSearchOutline} />
        </button>
        <span class="sep"></span>
        {#if ctx.kind === 'trash'}
          <button class="icon-btn" title={t.viewer.restore} aria-label={t.viewer.restore} disabled={busy} onclick={restore}>
            <Icon path={mdiHistory} />
          </button>
          <button class="icon-btn" title={`${t.selection.deleteForever} (⌫)`} aria-label={t.selection.deleteForever} disabled={busy} onclick={deleteForever}>
            <Icon path={mdiDeleteForeverOutline} />
          </button>
        {:else}
          <button class="icon-btn" title={`${t.viewer.trash} (⌫)`} aria-label={t.viewer.trash} disabled={busy} onclick={trash}>
            <Icon path={mdiDeleteOutline} />
          </button>
        {/if}
      </div>
    </div>

    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="stage"
      class:zoomed={zoom.zoomed}
      bind:this={stage}
      onpointerdown={onPointerDown}
      onpointermove={onPointerMove}
      onpointerup={onPointerUp}
      onpointercancel={onPointerUp}
      ondblclick={onDblClick}
    >
      {#if asset.kind === 'video'}
        {#key asset.id}
          <!-- svelte-ignore a11y_media_has_caption -->
          <video
            bind:this={videoEl}
            class="media"
            src={mediaUrl('original', asset.id)}
            poster={mediaUrl('preview', asset.id)}
            controls
            autoplay
            playsinline
          ></video>
        {/key}
      {:else}
        <div
          class="zoomable"
          class:live={zoom.live}
          style="transform: translateX({swipeDx}px) {zoom.transform}"
        >
          {#key asset.id}
            <img class="media thumb" src={mediaUrl('thumb', asset.id)} alt="" draggable="false" />
            {#if fullSrc && !fullFailed}
              <img
                class="media full"
                class:loaded={fullLoaded}
                src={fullSrc}
                alt={detail?.fileName ?? ''}
                draggable="false"
                onload={(e) => {
                  const img = e.currentTarget as HTMLImageElement;
                  natural = { w: img.naturalWidth, h: img.naturalHeight };
                  fullLoaded = true;
                }}
                onerror={() => (fullFailed = true)}
              />
            {/if}
          {/key}
        </div>
        {#if livePlaying && asset.livePhotoVideoId != null}
          <!-- svelte-ignore a11y_media_has_caption -->
          <video
            class="media live-video"
            src={mediaUrl('original', asset.livePhotoVideoId)}
            autoplay
            playsinline
            onended={() => (livePlaying = false)}
          ></video>
        {/if}
      {/if}

      {#if asset.offline}
        <div class="notice" role="status">
          <Icon path={mdiHarddiskRemove} size={20} />
          <span>{asset.kind === 'video' ? t.viewer.offlineVideo : t.viewer.offline}</span>
        </div>
      {:else if asset.broken || fullFailed}
        <div class="notice" role="status">
          <Icon path={mdiAlertCircleOutline} size={20} />{asset.broken ? t.viewer.broken : t.viewer.loadError}
        </div>
      {/if}
    </div>

    {#if prev}
      <button class="nav prev" aria-label={t.viewer.previous} title={`${t.viewer.previous} (←)`} onclick={() => go(-1)}>
        <Icon path={mdiChevronLeft} size={32} />
      </button>
    {/if}
    {#if next}
      <button class="nav next" aria-label={t.viewer.next} title={`${t.viewer.next} (→)`} onclick={() => go(1)}>
        <Icon path={mdiChevronRight} size={32} />
      </button>
    {/if}
  </div>

  {#if showInfo}
    <InfoPanel {detail} onclose={toggleInfo} onnavigate={close} />
  {/if}
</div>

<style>
  .viewer {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: flex;
    background: #000;
    color: #fff;
    outline: none;
    animation: fade 0.15s ease;
  }
  .viewer :global(:focus-visible) {
    outline-color: #fff;
  }
  .main {
    position: relative;
    flex: 1;
    min-width: 0;
    overflow: hidden;
  }
  .bar {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    z-index: 3;
    height: 64px;
    display: flex;
    align-items: center;
    padding: 0 12px;
    background: linear-gradient(to bottom, rgba(0, 0, 0, 0.55), transparent);
  }
  .caption {
    min-width: 0;
    margin-left: 8px;
    display: flex;
    align-items: baseline;
    gap: 10px;
    white-space: nowrap;
    overflow: hidden;
    text-shadow: 0 1px 3px rgba(0, 0, 0, 0.6);
  }
  .when {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .time {
    font-size: 13px;
    color: rgba(255, 255, 255, 0.8);
    font-variant-numeric: tabular-nums;
  }
  .bar-right {
    margin-left: auto;
    flex: none;
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .sep {
    width: 1px;
    height: 20px;
    margin: 0 6px;
    background: rgba(255, 255, 255, 0.24);
  }
  .bar .icon-btn.fav {
    color: #ff8a80;
  }
  .bar .icon-btn:hover:not(:disabled),
  .bar .icon-btn.on {
    background: rgba(255, 255, 255, 0.16);
  }
  .stage {
    position: absolute;
    inset: 0;
    overflow: hidden;
    touch-action: none;
    cursor: default;
  }
  .stage.zoomed {
    cursor: grab;
  }
  .stage.zoomed:active {
    cursor: grabbing;
  }
  .zoomable {
    position: absolute;
    inset: 0;
    transform-origin: center center;
    transition: transform 0.2s var(--ease-out);
    will-change: transform;
  }
  .zoomable.live {
    transition: none;
  }
  .media {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .thumb {
    filter: blur(2px);
  }
  .full {
    opacity: 0;
    transition: opacity 0.15s;
  }
  .full.loaded {
    opacity: 1;
  }
  video.media {
    background: #000;
  }
  .live-video {
    z-index: 1;
    pointer-events: none;
  }
  .notice {
    position: absolute;
    left: 50%;
    bottom: 32px;
    transform: translateX(-50%);
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 8px;
    max-width: min(560px, calc(100% - 48px));
    padding: 10px 16px;
    border-radius: 12px;
    background: rgba(0, 0, 0, 0.78);
    color: #ffcc80;
    font-weight: 500;
  }
  .notice :global(svg) {
    flex: none;
  }
  .nav {
    position: absolute;
    top: 50%;
    transform: translateY(-50%);
    z-index: 3;
    width: 56px;
    height: 56px;
    border-radius: 50%;
    border: 0;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.35);
    color: #fff;
    cursor: pointer;
    opacity: 0;
    transition: opacity 0.15s;
  }
  .main:hover .nav,
  .nav:focus-visible {
    opacity: 1;
  }
  @media (prefers-reduced-motion: reduce) {
    .viewer {
      animation: none;
    }
    .zoomable,
    .full,
    .nav {
      transition: none;
    }
  }
  .nav:hover {
    background: rgba(255, 255, 255, 0.2);
  }
  .prev {
    left: 16px;
  }
  .next {
    right: 16px;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
</style>
