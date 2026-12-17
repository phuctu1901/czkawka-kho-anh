import { api, errorMessage, events } from '../api';
import type { IndexStatus, MlStatus } from '../types';
import { emitChange } from './changes';
import { toasts } from './toasts.svelte';

/** While indexing, refresh open views at most this often so new photos trickle in. */
const LIVE_REFRESH_MS = 5000;

class Library {
  roots = $state<string[]>([]);
  ready = $state(false);
  status = $state<IndexStatus | null>(null);
  ml = $state<MlStatus | null>(null);
  private lastRefresh = 0;

  async init() {
    try {
      const [roots, status] = await Promise.all([api.getRoots(), api.indexStatus()]);
      this.roots = roots;
      this.status = status;
    } catch (e) {
      toasts.error(errorMessage(e));
    }
    this.ready = true;
    api.mlStatus().then((s) => (this.ml = s)).catch(() => {});
    events.onIndexStatus((s) => this.onIndexStatus(s)).catch(() => {});
    events.onMlStatus((s) => (this.ml = s)).catch(() => {});
  }

  private onIndexStatus(s: IndexStatus) {
    const wasRunning = this.status?.running ?? false;
    this.status = s;
    this.roots = s.roots;
    const now = Date.now();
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
