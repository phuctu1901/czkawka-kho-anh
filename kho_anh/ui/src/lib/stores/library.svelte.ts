import { api, errorMessage, events } from '../api';
import type { IndexStatus, LibraryChanged, MlStatus } from '../types';
import { emitChange } from './changes';
import { selection } from './selection.svelte';
import { toasts } from './toasts.svelte';

/** While indexing, refresh open views at most this often so new photos trickle in. */
const LIVE_REFRESH_MS = 5000;
/** Changes reported by the folder watcher are gathered this long, so a burst of files is one refresh. */
const WATCH_REFRESH_MS = 1500;

class Library {
  roots = $state<string[]>([]);
  ready = $state(false);
  status = $state<IndexStatus | null>(null);
  ml = $state<MlStatus | null>(null);
  private lastRefresh = 0;
  /** A scan of whole folders is running: its results are not reported id by id, so views reload. */
  private fullScan = false;
  private watched: LibraryChanged = { added: [], changed: [], removed: [] };
  private watchTimer: ReturnType<typeof setTimeout> | undefined;

  async init() {
    try {
      const [roots, status] = await Promise.all([api.getRoots(), api.indexStatus()]);
      this.roots = roots;
      this.status = status;
      this.fullScan = status.running;
    } catch (e) {
      toasts.error(errorMessage(e));
    }
    this.ready = true;
    api.mlStatus().then((s) => (this.ml = s)).catch(() => {});
    events.onIndexStatus((s) => this.onIndexStatus(s)).catch(() => {});
    events.onLibraryChanged((c) => this.onLibraryChanged(c)).catch(() => {});
    events.onMlStatus((s) => (this.ml = s)).catch(() => {});
  }

  private onLibraryChanged(c: LibraryChanged) {
    this.watched.added.push(...c.added);
    this.watched.changed.push(...c.changed);
    this.watched.removed.push(...c.removed);
    this.watchTimer ??= setTimeout(() => this.flushWatched(), WATCH_REFRESH_MS);
  }

  /** Open views patch themselves: gone files leave, changed ones are fetched again, counts are re-read. */
  private flushWatched() {
    const { added, changed, removed } = this.watched;
    this.watched = { added: [], changed: [], removed: [] };
    this.watchTimer = undefined;
    this.lastRefresh = Date.now();
    if (removed.length) {
      selection.remove(removed);
      emitChange({ type: 'deleted', ids: removed });
    }
    if (changed.length) emitChange({ type: 'updated', ids: changed });
    if (added.length || changed.length) emitChange({ type: 'reload' });
  }

  private onIndexStatus(s: IndexStatus) {
    const wasRunning = this.status?.running ?? false;
    this.status = s;
    this.roots = s.roots;
    const now = Date.now();
    // A full scan walks the folders first. Anything else that holds the index busy is the watcher or an
    // import adding the files it knows about, and those report on their own (`library-changed`, the import).
    if (s.running && (s.stage === 'scanning' || s.catchUp === 'fullScan')) this.fullScan = true;
    const fullScan = this.fullScan;
    if (!s.running) this.fullScan = false;
    if (!fullScan) return;
    if (wasRunning && !s.running) {
      this.lastRefresh = now;
      emitChange({ type: 'reload' });
    } else if (s.running && now - this.lastRefresh > LIVE_REFRESH_MS) {
      this.lastRefresh = now;
      emitChange({ type: 'reload' });
    }
  }

  async setRoots(roots: string[]) {
    await api.setRoots(roots);
    this.roots = roots;
    await this.scan();
  }

  async scan() {
    try {
      await api.startIndex();
      this.fullScan = true;
      if (this.status) this.status = { ...this.status, running: true, stage: 'scanning' };
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async startMl() {
    try {
      await api.startMl();
      this.ml = await api.mlStatus();
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
}

export const library = new Library();
