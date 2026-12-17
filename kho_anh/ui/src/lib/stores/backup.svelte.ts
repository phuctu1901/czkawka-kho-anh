import { api, errorMessage, events } from '../api';
import type { BackupConfig, BackupStatus, RestoreStatus } from '../types';

/** Backup state. Initialised the first time the backup page opens, then kept live by events. */
class Backup {
  config = $state<BackupConfig | null>(null);
  status = $state<BackupStatus | null>(null);
  restore = $state<RestoreStatus | null>(null);
  loadError = $state<string | null>(null);
  private listening = false;

  async init() {
    if (!this.listening) {
      this.listening = true;
      events.onBackupStatus((s) => (this.status = s)).catch(() => {});
      events.onRestoreStatus((s) => (this.restore = s)).catch(() => {});
    }
    await this.refresh();
  }

  async refresh() {
    try {
      const [config, status, restore] = await Promise.all([
        api.backupConfig(),
        api.backupStatus(),
        api.restoreStatus(),
      ]);
      this.config = config;
      this.status = status;
      this.restore = restore;
      this.loadError = null;
    } catch (e) {
      this.loadError = errorMessage(e);
    }
  }
}

export const backup = new Backup();
