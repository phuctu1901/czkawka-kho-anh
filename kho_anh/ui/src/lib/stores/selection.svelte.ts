import { SvelteMap } from 'svelte/reactivity';
import type { AssetSummary } from '../types';

/** What the current view can do with a selection; set by the page that owns the grid. */
export type SelectionContext =
  | { kind: 'library' }
  | { kind: 'trash' }
  | { kind: 'album'; albumId: number };

class Selection {
  readonly assets = new SvelteMap<number, AssetSummary>();
  /** Last clicked asset id, anchor for shift-click ranges. */
  anchor: number | null = null;
  context = $state<SelectionContext>({ kind: 'library' });

  get size() {
    return this.assets.size;
  }

  get ids(): number[] {
    return [...this.assets.keys()];
  }

  has(id: number) {
    return this.assets.has(id);
  }

  toggle(asset: AssetSummary) {
    if (this.assets.has(asset.id)) this.assets.delete(asset.id);
    else this.assets.set(asset.id, asset);
    this.anchor = asset.id;
  }

  setMany(list: AssetSummary[], selected: boolean) {
    for (const a of list) {
      if (selected) this.assets.set(a.id, a);
      else this.assets.delete(a.id);
    }
  }

  remove(ids: number[]) {
    for (const id of ids) this.assets.delete(id);
  }

  patch(ids: number[], patch: Partial<AssetSummary>) {
    for (const id of ids) {
      const a = this.assets.get(id);
      if (a) this.assets.set(id, { ...a, ...patch });
    }
  }

  clear() {
    this.assets.clear();
    this.anchor = null;
  }
}

export const selection = new Selection();
