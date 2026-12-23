import { api, errorMessage, events } from '../api';
import type { ImportRecord, ImportStatus, PhoneDevice } from '../types';
import { emitChange } from './changes';
import { toasts } from './toasts.svelte';

/** iPhone import state. Progress is followed from app start (`watch`); devices and history load when the page opens. */
class Phone {
  /** `null` until the first answer from the backend. */
  devices = $state<PhoneDevice[] | null>(null);
  loadError = $state<string | null>(null);
  status = $state<ImportStatus | null>(null);
  history = $state<ImportRecord[]>([]);
  /** Custom destination folder; `null` = the first library root. */
  destination = $state<string | null>(null);
  /** The user closed the summary of the last finished run. */
  summaryDismissed = $state(false);
  /** Bumped whenever the set of files in the library may have changed, so plans are recomputed. */
  revision = $state(0);
  private listening = false;

  private listen() {
    if (this.listening) return;
    this.listening = true;
    events.onPhoneDevices((d) => this.onDevices(d)).catch(() => {});
    events.onImportStatus((s) => this.onStatus(s)).catch(() => {});
  }

  /** Follows import progress from app start, for the shell's job list; devices load with the page. */
  watch() {
    this.listen();
    api.importStatus().then((s) => (this.status ??= s)).catch(() => {});
  }

  async init() {
    this.listen();
    await this.refresh();
  }

  async refresh() {
    try {
      const [devices, status, history] = await Promise.all([
        api.phoneDevices(),
        api.importStatus(),
        api.importHistory(),
      ]);
      this.devices = devices;
      this.status = status;
      this.history = history;
      this.loadError = null;
    } catch (e) {
      this.loadError = errorMessage(e);
    }
  }

  private onDevices(payload: unknown) {
    if (Array.isArray(payload)) this.devices = payload as PhoneDevice[];
    else api.phoneDevices().then((d) => (this.devices = d)).catch(() => {});
  }

  private onStatus(s: ImportStatus) {
    const wasRunning = this.status?.running ?? false;
    this.status = s;
    if (s.running) this.summaryDismissed = false;
    if (wasRunning && !s.running) this.libraryChanged();
  }

  /** Files arrived from somewhere else (Wi-Fi uploads): plans and the history are stale. */
  historyChanged() {
    this.revision++;
    api.importHistory().then((h) => (this.history = h)).catch(() => {});
  }

  private libraryChanged() {
    this.revision++;
    emitChange({ type: 'reload' });
    api.importHistory().then((h) => (this.history = h)).catch(() => {});
  }

  async start(deviceId: string) {
    try {
      await api.phoneStartImport(deviceId, this.destination);
      this.summaryDismissed = false;
      this.status = await api.importStatus();
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async cancel() {
    try {
      await api.phoneCancelImport();
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  /** Moves that import's files to the macOS Trash. The caller has already asked for confirmation. */
  async undo(id: number) {
    const res = await api.undoImport(id);
    this.libraryChanged();
    return res;
  }
}

export const phone = new Phone();
