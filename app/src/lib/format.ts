import type { Translate } from '@/lib/i18n/i18n-provider';

/**
 * A date (a day, without a time) in the active locale. The server stores a day as `YYYY-MM-DD`, so it is built from
 * its parts in UTC: a zone west of UTC would otherwise show the day before. Empty for a missing value.
 */
export function formatDay(value: string | null, locale: string): string {
  if (!value) {
    return '';
  }
  const [year, month, day] = value.split('-').map(Number);
  return new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeZone: 'UTC' }).format(
    Date.UTC(year, month - 1, day),
  );
}

/** A duration of whole minutes, such as `45 min`, `2 h` or `1 h 30 min`. */
export function formatDuration(minutes: number, t: Translate): string {
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (hours === 0) {
    return t('duration.minutes', { minutes: rest });
  }
  if (rest === 0) {
    return t('duration.hours', { hours });
  }
  return t('duration.hoursMinutes', { hours, minutes: rest });
}

/**
 * A date and time in the active locale. With a time zone name (the account's own), the time is shown in that
 * zone. Empty for a missing value.
 */
export function formatDateTime(value: string | null, locale: string, timeZone?: string): string {
  if (!value) {
    return '';
  }
  const date = new Date(value);
  const options: Intl.DateTimeFormatOptions = { dateStyle: 'medium', timeStyle: 'short' };
  try {
    return new Intl.DateTimeFormat(locale, { ...options, timeZone }).format(date);
  } catch {
    // The zone name is unknown to this browser: show the time in the browser's own zone.
    return new Intl.DateTimeFormat(locale, options).format(date);
  }
}

/** Time zones to choose from. The account's own zone is always in the list, even when the browser lacks it. */
export function timeZoneOptions(current: string): string[] {
  const supported =
    typeof Intl.supportedValuesOf === 'function' ? Intl.supportedValuesOf('timeZone') : [];
  if (current === '' || supported.includes(current)) {
    return supported.length > 0 ? [...supported] : [current || 'UTC'];
  }
  return [current, ...supported];
}

/** Today's date (`YYYY-MM-DD`) in a time zone, for the default day of a new entry. */
export function todayIn(timeZone: string): string {
  const options: Intl.DateTimeFormatOptions = { year: 'numeric', month: '2-digit', day: '2-digit' };
  try {
    return new Intl.DateTimeFormat('en-CA', { ...options, timeZone }).format(new Date());
  } catch {
    // The zone name is unknown to this browser: today in the browser's own zone.
    return new Intl.DateTimeFormat('en-CA', options).format(new Date());
  }
}

/** The weekday name of a day (`YYYY-MM-DD`) in the active locale, such as `Monday` or `lunes`. */
export function formatWeekday(value: string, locale: string): string {
  const [year, month, day] = value.split('-').map(Number);
  return new Intl.DateTimeFormat(locale, { weekday: 'long', timeZone: 'UTC' }).format(
    Date.UTC(year, month - 1, day),
  );
}

/**
 * The milliseconds of an instant the API sends (RFC 3339, with microseconds when the server keeps them). Some browsers
 * reject more than three fraction digits, so the fraction is cut to milliseconds before it is read.
 */
export function instantMillis(value: string): number {
  return Date.parse(value.replace(/\.(\d{3})\d+/, '.$1'));
}

/**
 * The clock time of an instant as `HH:MM` on a 24-hour clock, in a time zone (the zone the entry was written in). It only
 * reads a time back for a form; the day an entry belongs to always comes from the server (`work_date`).
 */
export function formatClockTime(instant: string, timeZone: string): string {
  const options: Intl.DateTimeFormatOptions = {
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  };
  const date = new Date(instantMillis(instant));
  try {
    return new Intl.DateTimeFormat('en-GB', { ...options, timeZone }).format(date);
  } catch {
    // The zone name is unknown to this browser: show the time in the browser's own zone.
    return new Intl.DateTimeFormat('en-GB', options).format(date);
  }
}

/** An elapsed time of whole seconds as `H:MM:SS`, the form a running timer shows. */
export function formatElapsed(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  const rest = whole % 60;
  return `${hours}:${String(minutes).padStart(2, '0')}:${String(rest).padStart(2, '0')}`;
}
