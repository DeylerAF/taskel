import { isOneOf } from '@/lib/validation';
import { addDays, startOfWeek } from '@/lib/week';

// The range of the staff dashboard (docs/milestones/M4-dashboard.md, Rules and App). A preset is worked out from the day of
// the caller, in the caller's zone, so "this week" moves on at midnight of the caller's zone; a custom range is the two dates
// the person chose. The server answers the same range for the same days.

/** The presets of the range picker, in the order the picker lists them. `custom` takes the two dates the person types. */
export const PERIOD_PRESETS = ['week', 'last-week', 'month', 'last-30', 'custom'] as const;

export type PeriodPreset = (typeof PERIOD_PRESETS)[number];

/** A range of local days, both ends included, as `YYYY-MM-DD`. */
export type DayRange = {
  from: string;
  to: string;
};

/** The longest range the server answers, both ends counted (docs/milestones/M4-dashboard.md, Rules). */
export const MAX_RANGE_DAYS = 366;

/** The years a range may use (the years of a work date, as the server checks them). */
const FIRST_YEAR = 2000;
const LAST_YEAR = 2100;

const DAY_MS = 86_400_000;

/** Why a range cannot be asked for, named by the message the picker shows. */
export type RangeProblem = 'incomplete' | 'order' | 'length' | 'years';

/** The URL parameters of the dashboard state (`?range=last-week&project=WEB`). */
export const DASHBOARD_PARAMS = {
  range: 'range',
  from: 'from',
  to: 'to',
  project: 'project',
  client: 'client',
  person: 'person',
} as const;

/** A day as the API writes it, that exists in the calendar (`2026-02-30` does not). */
export function isDay(value: string | null | undefined): value is string {
  if (!value || !/^\d{4}-\d{2}-\d{2}$/.test(value)) {
    return false;
  }
  const [year, month, day] = value.split('-').map(Number);
  const date = new Date(Date.UTC(year, month - 1, day));
  return (
    date.getUTCFullYear() === year && date.getUTCMonth() === month - 1 && date.getUTCDate() === day
  );
}

/** Milliseconds of a day at midnight UTC: the calendar day, with no zone taking part. */
function dayMillis(day: string): number {
  const [year, month, date] = day.split('-').map(Number);
  return Date.UTC(year, month - 1, date);
}

/** How many days a range holds, both ends included. A range that ends before it starts holds none. */
export function dayCount(range: DayRange): number {
  return (dayMillis(range.to) - dayMillis(range.from)) / DAY_MS + 1;
}

/** The problem with a range, or null when the server answers it. */
export function rangeProblem(range: DayRange): RangeProblem | null {
  if (!isDay(range.from) || !isDay(range.to)) {
    return 'incomplete';
  }
  if (!inYears(range.from) || !inYears(range.to)) {
    return 'years';
  }
  if (range.to < range.from) {
    return 'order';
  }
  if (dayCount(range) > MAX_RANGE_DAYS) {
    return 'length';
  }
  return null;
}

function inYears(day: string): boolean {
  const year = Number(day.slice(0, 4));
  return year >= FIRST_YEAR && year <= LAST_YEAR;
}

/** The last day of the month that holds `day`, as `YYYY-MM-DD`. */
function monthOf(day: string): DayRange {
  const [year, month] = day.split('-');
  // Day 0 of the next month index is the last day of this month (the index of `month` is one past it, as months count from 0).
  const last = new Date(Date.UTC(Number(year), Number(month), 0)).getUTCDate();
  return { from: `${year}-${month}-01`, to: `${year}-${month}-${String(last).padStart(2, '0')}` };
}

/** The range of a preset for `today`, the day of the caller (`YYYY-MM-DD`). `custom` has no preset range. */
export function presetRange(preset: Exclude<PeriodPreset, 'custom'>, today: string): DayRange {
  const monday = startOfWeek(today);
  switch (preset) {
    case 'week':
      return { from: monday, to: addDays(monday, 6) };
    case 'last-week':
      return { from: addDays(monday, -7), to: addDays(monday, -1) };
    case 'month':
      return monthOf(today);
    case 'last-30':
      return { from: addDays(today, -29), to: today };
  }
}

/** The preset of a URL parameter. A missing or unknown value is the current week, the server's own default. */
export function presetOf(value: string | null): PeriodPreset {
  const text = value ?? '';
  return isOneOf(PERIOD_PRESETS, text) ? text : 'week';
}
