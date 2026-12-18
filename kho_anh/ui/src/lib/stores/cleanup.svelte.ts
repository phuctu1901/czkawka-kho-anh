import { api, errorMessage, events } from '../api';
import type { CleanupStatus, CleanupTool, ScanTool, Similarity } from '../types';
import { emitChange, onChange } from './changes';
import { toasts } from './toasts.svelte';

type PerTool<T> = Record<CleanupTool, T>;

/**
 * State shared by the cleanup pages and the sidebar badges. Initialised by the sidebar, then kept
 * live by `cleanup-status` events and the library change bus.
 */
class Cleanup {
  status = $state<CleanupStatus | null>(null);
  loadError = $state<string | null>(null);
  /** Number of results per tool (groups, broken items, files of the current organize plan); `null` = unknown. */
  counts = $state<PerTool<number | null>>({ duplicates: null, similar: null, broken: null, organize: null });
  /** Bumped when a run of that tool ends, so its page reloads the stored results. */
  revision = $state<PerTool<number>>({ duplicates: 0, similar: 0, broken: 0, organize: 0 });
  private started = false;
  private countTimer: ReturnType<typeof setTimeout> | undefined;

  async init() {
    if (!this.started) {
      this.started = true;
      events.onCleanupStatus((s) => this.onStatus(s)).catch(() => {});
      // Trashing or restoring anywhere in the app changes the stored groups.
      onChange((c) => {
        if (c.type !== 'trashed' && c.type !== 'restored' && c.type !== 'deleted') return;
        clearTimeout(this.countTimer);
        this.countTimer = setTimeout(() => this.refreshCounts(), 300);
      });
      this.refreshCounts();
      this.restoreOrganizeCount();
    }
    await this.refresh();
  }

  async refresh() {
    try {
      this.status = await api.cleanupStatus();
      this.loadError = null;
    } catch (e) {
      this.loadError = errorMessage(e);
    }
  }

  /** The tool that is running right now, if any. */
  get runningTool(): CleanupTool | null {
    return this.status?.running ? this.status.tool : null;
  }

  private onStatus(s: CleanupStatus) {
    const before = this.runningTool;
    this.status = s;
    const now = s.running ? s.tool : null;
    if (before && before !== now) this.finished(before);
  }

  private finished(tool: CleanupTool) {
    this.revision[tool]++;
    if (tool === 'organize') {
      // Files moved: paths shown by open views are stale.
      this.counts.organize = null;
      emitChange({ type: 'reload' });
    } else {
      this.refreshCount(tool);
    }
  }

  refreshCounts() {
    for (const tool of ['duplicates', 'similar', 'broken'] as const) this.refreshCount(tool);
  }

  /** Badge of the plan previewed before the app was closed. Planning reads the whole index: once per start. */
  private restoreOrganizeCount() {
    api
      .organizeLastPlan()
      .then((last) => (this.counts.organize = last ? last.plan.toMove : null))
      .catch(() => {});
  }

  /** How the last run of `tool` ended, when it did not simply finish. */
  outcome(tool: CleanupTool): { stopped: boolean; error: string | null } | null {
    const s = this.status;
    if (!s || s.running || s.tool !== tool || (!s.stopped && !s.lastError)) return null;
    return { stopped: s.stopped, error: s.lastError };
  }

  private refreshCount(tool: ScanTool) {
    const request =
      tool === 'duplicates'
        ? api.duplicateGroups(0, 1)
        : tool === 'similar'
          ? api.similarGroups(0, 1)
          : api.brokenItems(0, 1);
    // The badge is optional; the tool's own page reports load errors.
    request.then((r) => (this.counts[tool] = r.total)).catch(() => {});
  }

  async start(tool: ScanTool, similarity?: Similarity) {
    try {
      await api.cleanupStart(tool, similarity ? { similarity } : undefined);
      await this.afterStart(tool);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  /** Applies the last organize plan. Rejects with the backend's message (drive offline, another job running). */
  async applyOrganize() {
    await api.organizeApply();
    await this.afterStart('organize');
  }

  private async afterStart(tool: CleanupTool) {
    await this.refresh();
    // A run short enough to end before the first status event still has to refresh its page.
    if (this.runningTool !== tool) this.finished(tool);
  }

  async stop() {
    try {
      await api.cleanupStop();
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
}

export const cleanup = new Cleanup();
