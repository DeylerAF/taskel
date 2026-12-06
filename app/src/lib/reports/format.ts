import { formatDuration } from '@/lib/format';
import type { Translate } from '@/lib/i18n/i18n-provider';

// The figures of the dashboard. The server counts whole minutes; the page shows hours with one decimal, and its only
// arithmetic is that change of unit. Every other figure is shown as the server sent it.

const MINUTES_PER_HOUR = 60;

/** Minutes as hours (`150` is `2.5`), for a chart value or a table cell. */
export function hoursOf(minutes: number): number {
  return minutes / MINUTES_PER_HOUR;
}

const formats = new Map<string, Intl.NumberFormat>();

/** Hours with one decimal in the active locale (`2,5` in Spanish, `2.5` in English). `signed` shows a plus or a minus. */
export function formatHoursNumber(hours: number, locale: string, signed = false): string {
  const key = `${locale}|${signed ? 'signed' : 'plain'}`;
  let format = formats.get(key);
  if (!format) {
    format = new Intl.NumberFormat(locale, {
      minimumFractionDigits: 1,
      maximumFractionDigits: 1,
      signDisplay: signed ? 'exceptZero' : 'auto',
    });
    formats.set(key, format);
  }
  return format.format(hours);
}

/** A whole count in the active locale, such as `1.204`. */
export function formatCount(value: number, locale: string): string {
  return new Intl.NumberFormat(locale).format(value);
}

/** A day (`YYYY-MM-DD`) in short form, such as `9 nov` or `Nov 9`, for an axis. */
export function formatDayShort(day: string, locale: string): string {
  const [year, month, date] = day.split('-').map(Number);
  return new Intl.DateTimeFormat(locale, {
    day: 'numeric',
    month: 'short',
    timeZone: 'UTC',
  }).format(Date.UTC(year, month - 1, date));
}

/** A response time in minutes (a median or a 90th percentile): `45 min`, `2 h 30 min`, or no data when there is none. */
export function formatResponseTime(minutes: number | null, t: Translate): string {
  if (minutes === null) {
    return t('dashboard.kpi.noData');
  }
  return formatDuration(Math.round(minutes), t);
}
