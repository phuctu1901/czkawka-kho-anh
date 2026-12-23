// Library change bus: actions emit, open views (timelines, grids, viewer) patch themselves.

export type AssetChange =
  | { type: 'favorite'; ids: number[]; favorite: boolean }
  | { type: 'trashed'; ids: number[] }
  | { type: 'restored'; ids: number[] }
  | { type: 'deleted'; ids: number[] }
  | { type: 'album-added'; albumId: number; ids: number[] }
  | { type: 'album-removed'; albumId: number; ids: number[] }
  | { type: 'albums' }
  | { type: 'people' }
  /** Files changed on disk (new content, new path or date); views showing them fetch them again. */
  | { type: 'updated'; ids: number[] }
  | { type: 'reload' };

type Listener = (c: AssetChange) => void;
const listeners = new Set<Listener>();

export function emitChange(c: AssetChange) {
  for (const l of listeners) l(c);
}

export function onChange(l: Listener): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** Applies a change to a plain list view (search results, map selection) that shows non-trashed assets. */
export function applyToList<T extends { id: number; favorite: boolean }>(list: T[], c: AssetChange): T[] {
  switch (c.type) {
    case 'favorite': {
      const ids = new Set(c.ids);
      return list.map((a) => (ids.has(a.id) ? { ...a, favorite: c.favorite } : a));
    }
    case 'trashed':
    case 'deleted': {
      const ids = new Set(c.ids);
      return list.filter((a) => !ids.has(a.id));
    }
    default:
      return list;
  }
}
