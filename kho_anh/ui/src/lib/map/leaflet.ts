// Lazy Leaflet loader so the map code stays out of the main bundle.
import type * as L from 'leaflet';
import { t } from '../i18n';
import { tileUrlTemplate } from '../api';

/** Resolved on use, not at import: the Tauri bridge (or the dev fixture) must be in place first. */
export const tileUrl = () => tileUrlTemplate();
export const TILE_ATTRIBUTION = `<a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">${t.map.attribution}</a>`;

export type Leaflet = typeof L;

let loading: Promise<Leaflet> | null = null;

export function loadLeaflet(): Promise<Leaflet> {
  loading ??= Promise.all([import('leaflet'), import('leaflet/dist/leaflet.css')]).then(([L]) => L);
  return loading;
}

/** Minimal typing of leaflet.markercluster 2.x (its bundled types target Leaflet 2's own typings). */
export interface ClusterLike {
  getChildCount(): number;
  getAllChildMarkers(): L.Marker[];
}
export interface ClusterGroupOptions {
  chunkedLoading?: boolean;
  showCoverageOnHover?: boolean;
  maxClusterRadius?: number;
  iconCreateFunction?: (cluster: ClusterLike) => L.DivIcon;
}
export type ClusterGroup = L.FeatureGroup & {
  addLayers(layers: L.Layer[]): ClusterGroup;
};

export async function loadMarkerCluster(): Promise<{
  MarkerClusterGroup: new (options?: ClusterGroupOptions) => ClusterGroup;
}> {
  const [mod] = await Promise.all([
    import('leaflet.markercluster'),
    import('leaflet.markercluster/dist/MarkerCluster.Default.css'),
    loadLeaflet(),
  ]);
  return mod as unknown as { MarkerClusterGroup: new (options?: ClusterGroupOptions) => ClusterGroup };
}
