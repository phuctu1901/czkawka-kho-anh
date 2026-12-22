// User-facing asset operations: call the backend, report the outcome, broadcast the change.
import { api, errorMessage } from './api';
import { t } from './i18n';
import { emitChange } from './stores/changes';
import { confirmDialog, pickAlbum } from './stores/dialogs.svelte';
import { selection } from './stores/selection.svelte';
import { toasts } from './stores/toasts.svelte';
import type { ScanTool } from './types';

async function run<T>(fn: () => Promise<T>): Promise<T | undefined> {
  try {
    return await fn();
  } catch (e) {
    toasts.error(errorMessage(e) || t.toast.error);
    return undefined;
  }
}

export async function setFavorite(ids: number[], favorite: boolean): Promise<boolean> {
  if (!ids.length) return false;
  const ok = await run(() => api.setFavorite(ids, favorite).then(() => true));
  if (!ok) return false;
  selection.patch(ids, { favorite });
  emitChange({ type: 'favorite', ids, favorite });
  if (ids.length > 1) toasts.show(favorite ? t.toast.favorited(ids.length) : t.toast.unfavorited(ids.length));
  return true;
}

export async function trash(ids: number[]): Promise<boolean> {
  if (!ids.length) return false;
  const ok = await run(() => api.trashAssets(ids).then(() => true));
  if (!ok) return false;
  selection.remove(ids);
  emitChange({ type: 'trashed', ids });
  toastTrashed(ids);
  return true;
}

/** The app trash is the safety net, so every move into it offers the way back right away. */
function toastTrashed(ids: number[]) {
  toasts.withAction(t.toast.trashed(ids.length), { label: t.common.undo, run: () => void restore(ids) });
}

/** Trash from a cleanup page: the backend refuses to empty a duplicate or similar group. */
export async function cleanupTrash(tool: ScanTool, ids: number[]): Promise<boolean> {
  if (!ids.length) return false;
  const ok = await run(() => api.cleanupTrash(tool, ids).then(() => true));
  if (!ok) return false;
  selection.remove(ids);
  emitChange({ type: 'trashed', ids });
  toastTrashed(ids);
  return true;
}

export async function restore(ids: number[]): Promise<boolean> {
  if (!ids.length) return false;
  const ok = await run(() => api.restoreAssets(ids).then(() => true));
  if (!ok) return false;
  selection.remove(ids);
  emitChange({ type: 'restored', ids });
  toasts.show(t.toast.restored(ids.length));
  return true;
}

/** Moves files to the macOS Trash after confirmation. `ids === null` empties the whole trash. */
export async function emptyTrash(ids: number[] | null, count: number): Promise<boolean> {
  if (count === 0) return false;
  const ok = await confirmDialog({
    title: ids ? t.trash.confirmSelectedTitle : t.trash.confirmTitle,
    body: t.trash.confirmBody(count),
    confirmLabel: t.trash.confirmButton,
    danger: true,
  });
  if (!ok) return false;
  const res = await run(() => api.emptyTrash(ids));
  if (!res) return false;
  if (ids) selection.remove(ids);
  else selection.clear();
  emitChange(ids ? { type: 'deleted', ids } : { type: 'reload' });
  if (res.moved) toasts.show(t.toast.emptied(res.moved));
  if (res.errors.length) toasts.error(`${t.toast.emptyErrors(res.errors.length)}: ${res.errors.slice(0, 3).join('; ')}`);
  return true;
}

export async function addToAlbum(ids: number[]): Promise<boolean> {
  if (!ids.length) return false;
  const album = await pickAlbum();
  if (!album) return false;
  const ok = await run(() => api.addToAlbum(album.id, ids).then(() => true));
  if (!ok) return false;
  emitChange({ type: 'album-added', albumId: album.id, ids });
  emitChange({ type: 'albums' });
  toasts.show(t.toast.addedToAlbum(ids.length, album.name));
  return true;
}

export async function removeFromAlbum(albumId: number, ids: number[]): Promise<boolean> {
  if (!ids.length) return false;
  const ok = await run(() => api.removeFromAlbum(albumId, ids).then(() => true));
  if (!ok) return false;
  selection.remove(ids);
  emitChange({ type: 'album-removed', albumId, ids });
  emitChange({ type: 'albums' });
  toasts.show(t.toast.removedFromAlbum(ids.length));
  return true;
}

export async function revealInFinder(id: number) {
  await run(() => api.revealInFinder(id));
}
