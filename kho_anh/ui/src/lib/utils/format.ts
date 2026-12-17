import { t } from '../i18n';

export function formatBytes(bytes: number): string {
  const units = t.units.bytes;
  let v = bytes;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  const digits = i === 0 || v >= 100 ? 0 : 1;
  return `${v.toLocaleString(t.locale, { maximumFractionDigits: digits })} ${units[i]}`;
}

/** Video duration "m:ss" or "h:mm:ss". */
export function formatDuration(ms: number | null): string {
  if (ms == null) return '';
  const total = Math.round(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/** Exposure time in seconds → "1/250 s" or "2 s". */
export function formatExposure(sec: number | null): string {
  if (sec == null || sec <= 0) return '';
  if (sec >= 1) return `${Number(sec.toFixed(1))} s`;
  return `1/${Math.round(1 / sec)} s`;
}

export function formatNumber(n: number, digits = 1): string {
  return n.toLocaleString(t.locale, { maximumFractionDigits: digits });
}
