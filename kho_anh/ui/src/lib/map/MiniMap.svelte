<script lang="ts">
  import { TILE_ATTRIBUTION, tileUrl, loadLeaflet } from './leaflet';

  let { lat, lon }: { lat: number; lon: number } = $props();
  let el: HTMLDivElement | undefined = $state();

  $effect(() => {
    const container = el;
    const pos: [number, number] = [lat, lon];
    if (!container) return;
    let map: import('leaflet').Map | null = null;
    let cancelled = false;
    loadLeaflet().then((L) => {
      if (cancelled) return;
      map = L.map(container, { zoomControl: false, attributionControl: true }).setView(pos, 13);
      L.tileLayer(tileUrl(), { maxZoom: 19, attribution: TILE_ATTRIBUTION }).addTo(map);
      L.circleMarker(pos, {
        radius: 8,
        color: '#fff',
        weight: 2,
        fillColor: '#4250af',
        fillOpacity: 1,
      }).addTo(map);
      map.attributionControl.setPrefix(false);
    });
    return () => {
      cancelled = true;
      map?.remove();
    };
  });
</script>

<div class="mini-map" bind:this={el}></div>

<style>
  .mini-map {
    height: 200px;
    border-radius: 12px;
    overflow: hidden;
    background: var(--tile-bg);
    z-index: 0;
  }
  :global(.dark) .mini-map :global(.leaflet-tile-pane) {
    filter: invert(1) hue-rotate(180deg) brightness(0.9) contrast(0.9);
  }
</style>
