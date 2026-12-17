import { open } from '@tauri-apps/plugin-dialog';
import { t } from './i18n';
import { toasts } from './stores/toasts.svelte';

/** Native folder picker (tauri-plugin-dialog). Returns null when cancelled or unavailable. */
export async function pickFolder(): Promise<string | null> {
  try {
    const res = await open({ directory: true, multiple: false, title: t.settings.dialogTitle });
    return typeof res === 'string' ? res : null;
  } catch {
    toasts.error(t.settings.pickerUnavailable);
    return null;
  }
}
