import { api, errorMessage, events } from '../api';
import type { BackupConfig, BackupStatus, RestoreStatus } from '../types';

/** Backup state. Events are followed from app start (`watch`); the full state loads when the backup page opens. */
class Backup {
  config = $state<BackupConfig | null>(null);
  status = $state<BackupStatus | null>(null);
  restore = $state<RestoreStatus | null>(null);
  loadError = $state<string | null>(null);
  private listening = false;

  private listen() {
    if (this.listening) return;
    this.listening = true;
    events.onBackupStatus((s) => (this.status = s)).catch(() => {});
    events.onRestoreStatus((s) => (this.restore = s)).catch(() => {});
  }

  /**
   * Follows backup and restore progress from app start, for the shell's job list. Deliberately does
   * not ask for the backup status: that request makes the backend check the Drive quota (network
   * and Keychain), which must wait until the user opens the backup page.
   */
  watch() {
    this.listen();
    api.restoreStatus().then((r) => (this.restore ??= r)).catch(() => {});
  }

  async init() {
    this.listen();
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
