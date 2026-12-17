import { t } from '../i18n';

export interface LocalDateParts {
  year: number;
  month: number; // 1-12
  day: number;
  hour: number;
  minute: number;
  second: number;
}

/** Parses the backend's local "YYYY-MM-DDTHH:MM:SS" without any timezone conversion. */
export function parseLocal(s: string | null): LocalDateParts | null {
  if (!s) return null;
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:[T ](\d{2}):(\d{2})(?::(\d{2}))?)?/.exec(s);
  if (!m) return null;
  return {
    year: +m[1],
    month: +m[2],
    day: +m[3],
    hour: m[4] ? +m[4] : 0,
    minute: m[5] ? +m[5] : 0,
    second: m[6] ? +m[6] : 0,
  };
}

/** "YYYY-MM-DD" day key of a takenAt string (or "" for undated). */
export function dayKey(takenAt: string | null): string {
  return takenAt ? takenAt.slice(0, 10) : '';
}

const dayFormatter = new Intl.DateTimeFormat(t.locale, {
  weekday: 'long',
  day: 'numeric',
  month: 'short',
  year: 'numeric',
});
const timeFormatter = new Intl.DateTimeFormat(t.locale, { hour: '2-digit', minute: '2-digit' });
const shortDateFormatter = new Intl.DateTimeFormat(t.locale, {
  day: 'numeric',
  month: 'short',
  year: 'numeric',
});

function toDate(p: LocalDateParts): Date {
  return new Date(p.year, p.month - 1, p.day, p.hour, p.minute, p.second);
}

/** Day header like Immich (vi): "Thứ Bảy, 12 thg 4, 2025". */
export function formatDayHeader(key: string): string {
  const p = parseLocal(key);
  return p ? dayFormatter.format(toDate(p)) : t.timeline.undated;
}

/** Month heading for a bucket key "YYYY-MM" → "Tháng 4, 2025". */
export function formatMonthHeader(bucketKey: string): string {
  if (bucketKey === 'undated') return t.timeline.undated;
  const [y, m] = bucketKey.split('-').map(Number);
  return t.date.month(m, y);
}

export function formatDateTime(takenAt: string | null): { date: string; time: string } | null {
  const p = parseLocal(takenAt);
  if (!p) return null;
  const d = toDate(p);
  return { date: dayFormatter.format(d), time: timeFormatter.format(d) };
}

/** Formats an ISO-ish timestamp (may carry a timezone) as a short local date. */
export function formatShortDate(s: string | null): string {
  if (!s) return '';
  const d = new Date(s);
  if (Number.isNaN(d.getTime())) {
    const p = parseLocal(s);
    return p ? shortDateFormatter.format(toDate(p)) : s;
  }
  return shortDateFormatter.format(d);
}

export function formatShortDateTime(s: string | null): string {
  if (!s) return '';
  const d = new Date(s);
  if (Number.isNaN(d.getTime())) return s;
  return `${shortDateFormatter.format(d)} ${timeFormatter.format(d)}`;
}

/** Today's local date as "YYYY-MM-DD". */
export function todayString(now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}
