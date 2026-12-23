import { api, errorMessage, events } from '../api';
import type { WifiSettings, WifiStatus } from '../types';
import { phone } from './phone.svelte';

/** Wi-Fi backup from the Immich phone app. Followed from app start (`watch`) for the shell's job list. */
class Wifi {
  /** `null` until the first answer from the backend. */
  status = $state<WifiStatus | null>(null);
  loadError = $state<string | null>(null);
  private listening = false;

  /** Reading the status touches neither the network nor the Keychain, so it is safe at app start. */
  watch() {
    if (this.listening) return;
    this.listening = true;
    events.onWifiStatus((s) => this.onStatus(s)).catch(() => {});
    void this.refresh();
  }

  async refresh() {
    try {
      this.onStatus(await api.wifiStatus());
      this.loadError = null;
    } catch (e) {
      this.loadError = errorMessage(e);
    }
  }

  private onStatus(s: WifiStatus) {
    const before = this.status?.receiving;
    this.status = s;
    // The backend reports the new photos itself (`library-changed`); the import history is read on demand.
    if (before?.indexing && !s.receiving.indexing) phone.historyChanged();
  }

  private settings(): WifiSettings | null {
    const s = this.status;
    return s && { enabled: s.enabled, port: s.port, destination: s.destination, allInterfaces: s.allInterfaces };
  }

  /** Rejects with the backend's (Vietnamese) message when the settings are refused. */
  async change(patch: Partial<WifiSettings>) {
    const current = this.settings();
    if (!current) return;
    this.onStatus(await api.wifiSetSettings({ ...current, ...patch }));
  }

  async setOwner(email: string, password: string) {
    this.onStatus(await api.wifiSetOwner(email, password));
  }

  async revoke(id: string) {
    this.onStatus(await api.wifiRevokeDevice(id));
  }

  async revokeAll() {
    this.onStatus(await api.wifiRevokeAll());
  }
}

export const wifi = new Wifi();
