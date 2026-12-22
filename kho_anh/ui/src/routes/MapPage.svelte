<script lang="ts">
  import { mdiClose, mdiMapMarkerOffOutline } from '@mdi/js';
  import type * as Leaf from 'leaflet';
  import { api, errorMessage, mediaUrl } from '../lib/api';
  import ErrorState from '../lib/components/ErrorState.svelte';
  import Icon from '../lib/components/Icon.svelte';
  import { t } from '../lib/i18n';
  import {
    TILE_ATTRIBUTION,
    tileUrl,
    loadLeaflet,
    loadMarkerCluster,
    type ClusterLike,
  } from '../lib/map/leaflet';
  import { onChange } from '../lib/stores/changes';
  import { toasts } from '../lib/stores/toasts.svelte';
  import { viewer, type ViewerNav } from '../lib/stores/viewer.svelte';
  import type { MapPoint } from '../lib/types';

  const PAGE = 200;

  let el: HTMLDivElement | undefined = $state();
  let points = $state<MapPoint[] | null>(null);
  let panelIds = $state<number[] | null>(null);
  let shown = $state(PAGE);
  let loadError = $state<string | null>(null);
  let attempt = $state(0);

  $effect(() => {
    if (!el) return;
    void attempt;
    const container: HTMLDivElement = el;
    let map: Leaf.Map | null = null;
    let cluster: Leaf.FeatureGroup | null = null;
    let cancelled = false;
    let fitted = false;

    async function render(list: MapPoint[]) {
      const L = await loadLeaflet();
      const { MarkerClusterGroup } = await loadMarkerCluster();
      if (cancelled) return;
      if (!map) {
        map = L.map(container, { worldCopyJump: true, minZoom: 2 }).setView([16, 106], 5);
        L.tileLayer(tileUrl(), { maxZoom: 19, attribution: TILE_ATTRIBUTION }).addTo(map);
        map.attributionControl.setPrefix(false);
      }
      if (cluster) map.removeLayer(cluster);
      const group = new MarkerClusterGroup({
        chunkedLoading: true,
        showCoverageOnHover: false,
        maxClusterRadius: 60,
        iconCreateFunction: (c) => {
          const n = c.getChildCount();
          const size = n < 10 ? 34 : n < 100 ? 40 : n < 1000 ? 48 : 56;
          return L.divIcon({
            html: `<span>${n.toLocaleString(t.locale)}</span>`,
            className: 'kho-cluster',
            iconSize: [size, size],
          });
        },
      });
      const icon = L.divIcon({ className: 'kho-marker', iconSize: [14, 14] });
      const markers = list.map((p) => {
        const m = L.marker([p.lat, p.lon], { icon });
        (m as Leaf.Marker & { assetId: number }).assetId = p.id;
        return m;
      });
      group.addLayers(markers);
      group.on('clusterclick', (e: Leaf.LeafletEvent) => {
        const c = (e as unknown as { layer: ClusterLike }).layer;
        showPanel(c.getAllChildMarkers().map((m) => (m as Leaf.Marker & { assetId: number }).assetId));
      });
      group.on('click', (e: Leaf.LeafletEvent) => {
        const m = (e as unknown as { layer: Leaf.Marker & { assetId?: number } }).layer;
        if (m.assetId != null) showPanel([m.assetId]);
      });
      map.addLayer(group);
      cluster = group;
      // Frame the photos once; later live refreshes (while indexing) keep the user's view.
      if (list.length && !fitted) {
        fitted = true;
        const bounds = L.latLngBounds(list.map((p) => [p.lat, p.lon] as [number, number]));
        map.fitBounds(bounds, { padding: [40, 40], maxZoom: 12 });
      }
    }

    function load() {
      api
        .mapPoints({})
        .then((list) => {
          if (cancelled) return;
          points = list;
          loadError = null;
          void render(list);
        })
        .catch((e) => {
          if (cancelled) return;
          // A failed first load is its own state, not "no photos with GPS".
          if (points === null) loadError = errorMessage(e);
          else toasts.error(errorMessage(e));
        });
    }

    load();
    const off = onChange((c) => {
      if (c.type === 'reload' || c.type === 'trashed' || c.type === 'restored' || c.type === 'deleted') load();
    });
    return () => {
      cancelled = true;
      off();
      map?.remove();
    };
  });

  function showPanel(ids: number[]) {
    panelIds = ids;
    shown = PAGE;
  }

  function onPanelScroll(e: Event) {
    const s = e.currentTarget as HTMLElement;
    if (panelIds && s.scrollTop + s.clientHeight > s.scrollHeight - 400 && shown < panelIds.length) shown += PAGE;
  }

  /** Viewer navigation over a list of ids; details are fetched on demand. */
  function idNav(ids: number[]): ViewerNav {
    return {
      async neighbor(id, dir) {
        const next = ids[ids.indexOf(id) + dir];
        return next == null ? null : api.assetDetail(next);
      },
    };
  }

  async function open(id: number) {
    try {
      const d = await api.assetDetail(id);
      viewer.open(d, idNav(panelIds ?? [id]));
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
</script>

<div class="map-page">
  <h1 class="visually-hidden">{t.map.title}</h1>
  <div class="map" bind:this={el}></div>

  {#if loadError !== null}
    <div class="overlay-error">
      <ErrorState title={t.map.loadError} detail={loadError} onretry={() => ((loadError = null), attempt++)} />
    </div>
  {:else if points === null}
    <div class="overlay-empty" role="status">
      <div class="spinner small"></div>
      <span>{t.map.loading}</span>
    </div>
  {:else if points.length === 0}
    <div class="overlay-empty">
      <Icon path={mdiMapMarkerOffOutline} size={40} />
      <span><strong>{t.map.empty}</strong><br />{t.map.emptyHint}</span>
    </div>
  {/if}

  {#if panelIds}
    <aside class="panel" aria-label={t.map.selected(panelIds.length)} onscroll={onPanelScroll}>
      <header>
        <span>{t.map.selected(panelIds.length)}</span>
        <button class="icon-btn" aria-label={t.map.closePanel} title={t.map.closePanel} onclick={() => (panelIds = null)}>
          <Icon path={mdiClose} />
        </button>
      </header>
      <div class="thumbs">
        {#each panelIds.slice(0, shown) as id (id)}
          <button class="thumb" aria-label={t.map.openPhoto} onclick={() => open(id)}>
            <img src={mediaUrl('thumb', id)} alt="" loading="lazy" decoding="async" />
          </button>
        {/each}
      </div>
    </aside>
  {/if}
</div>

<style>
  .map-page {
    position: relative;
    height: 100%;
    display: flex;
  }
  .map {
    flex: 1;
    height: 100%;
    z-index: 0;
    background: var(--tile-bg);
  }
  :global(.dark) .map :global(.leaflet-tile-pane) {
    filter: invert(1) hue-rotate(180deg) brightness(0.9) contrast(0.9);
  }
  .map :global(.kho-cluster) {
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--primary);
    color: var(--primary-fg);
    font-weight: 700;
    font-size: 13px;
    border: 3px solid rgba(255, 255, 255, 0.85);
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.35);
  }
  .map :global(.kho-marker) {
    border-radius: 50%;
    background: var(--primary);
    border: 2px solid #fff;
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.4);
  }
  .overlay-empty {
    position: absolute;
    top: 24px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 20px;
    border-radius: 14px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow);
  }
  .overlay-error {
    position: absolute;
    inset: 0;
    z-index: 500;
    display: grid;
    place-items: center;
    background: var(--bg);
  }
  .thumb:focus-visible {
    outline-offset: -2px;
  }
  .panel {
    width: 360px;
    flex: none;
    height: 100%;
    overflow-y: auto;
    border-left: 1px solid var(--border);
    background: var(--bg);
  }
  .panel header {
    position: sticky;
    top: 0;
    z-index: 1;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 8px 8px 16px;
    background: var(--bg);
    font-weight: 600;
  }
  .thumbs {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
    padding: 0 8px 16px;
  }
  .thumb {
    aspect-ratio: 1;
    border: 0;
    padding: 0;
    cursor: pointer;
    background: var(--tile-bg);
    overflow: hidden;
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .thumb:hover img {
    opacity: 0.85;
  }
</style>
