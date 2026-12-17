import type { AssetSummary } from '../types';
import type { SelectionContext } from './selection.svelte';

/** Supplies neighbours to the viewer; timelines load adjacent buckets on demand. */
export interface ViewerNav {
  neighbor(id: number, dir: 1 | -1): Promise<AssetSummary | null>;
  /** Called with the last shown asset when the viewer closes (e.g. to scroll it into view). */
  onClose?(id: number): void;
}

class Viewer {
  asset = $state<AssetSummary | null>(null);
  nav: ViewerNav | null = null;
  context = $state<SelectionContext>({ kind: 'library' });

  open(asset: AssetSummary, nav: ViewerNav | null, context: SelectionContext = { kind: 'library' }) {
    this.nav = nav;
    this.context = context;
    this.asset = asset;
  }

  close() {
    const last = this.asset;
    const nav = this.nav;
    this.asset = null;
    this.nav = null;
    if (last) nav?.onClose?.(last.id);
  }
}

export const viewer = new Viewer();

/** Navigation over a fixed, fully known list (search results, map cluster, memory). */
export function listNav(list: () => AssetSummary[]): ViewerNav {
  return {
    async neighbor(id, dir) {
      const items = list();
      const i = items.findIndex((a) => a.id === id);
      if (i < 0) return null;
      return items[i + dir] ?? null;
    },
  };
}
