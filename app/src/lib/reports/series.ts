import type { TicketWeek, TimeReportRow } from '@/types/api';
import { OTHER_COLOR, slotColor } from './palette';
import { formatDayShort, hoursOf } from './format';

// The data of the charts, shaped from the rows the server answered. Shaping only pivots and names the rows: every value is the
// server's, except the minutes of the other projects of a stacked chart, which the page adds up per day (docs/milestones/M6-assistant.md,
// item 9). The one change of unit is minutes to hours (`hoursOf`).

/** One series of a stacked chart: a project with its colour slot, or the other projects drawn together. */
export type StackSeries = {
  /** The key the chart reads the series' hours by (`s0`, `s1`, …); the minutes are under `m0`, `m1`, … */
  dataKey: string;
  /** The project key; empty for the series of the other projects. */
  key: string;
  /** The name the series is shown with. */
  name: string;
  color: string;
  other: boolean;
};

/** The stacked chart: one row per day of the range, in order, and one series per coloured project and one for the rest. */
export type StackData = {
  series: StackSeries[];
  rows: Array<Record<string, string | number>>;
  /** The projects with time in the range, coloured or not: the count the summary names. */
  projects: number;
};

/**
 * The rows of a stacked chart. `days` are the day rows of the time report (zero-filled, in order, with the server's totals),
 * `split` are the rows of the same report split by project. A project with a colour slot keeps its own series, in slot order. The
 * projects without a slot are drawn together as one series named `otherName`: its minutes on a day are the sum of theirs on that
 * day, so no two projects of the rest are drawn apart. The day totals stay the server's.
 */
export function buildStack(
  days: TimeReportRow[],
  split: TimeReportRow[],
  slots: Map<string, number>,
  locale: string,
  otherName: string,
): StackData {
  const names = new Map<string, string>();
  for (const row of split) {
    if (row.split_key !== null && !names.has(row.split_key)) {
      names.set(row.split_key, row.split_label ?? row.split_key);
    }
  }
  const projectKeys = [...names.keys()];
  const coloured = projectKeys
    .filter((key) => slots.has(key))
    .sort((a, b) => (slots.get(a) ?? 0) - (slots.get(b) ?? 0));
  const rest = projectKeys.filter((key) => !slots.has(key));

  const series: StackSeries[] = coloured.map((key, index) => ({
    dataKey: `s${index}`,
    key,
    name: `${key} · ${names.get(key) ?? key}`,
    color: slotColor(slots.get(key) ?? 0),
    other: false,
  }));
  if (rest.length > 0) {
    series.push({
      dataKey: `s${series.length}`,
      key: '',
      name: otherName,
      color: OTHER_COLOR,
      other: true,
    });
  }

  // The series each project adds its minutes to: its own, or the series of the other projects.
  const seriesOf = new Map<string, number>();
  coloured.forEach((key, index) => seriesOf.set(key, index));
  rest.forEach((key) => seriesOf.set(key, series.length - 1));

  const minutesByDay = new Map<string, number[]>();
  for (const row of split) {
    const index = row.split_key === null ? undefined : seriesOf.get(row.split_key);
    if (index === undefined) {
      continue;
    }
    const cells = minutesByDay.get(row.key) ?? new Array<number>(series.length).fill(0);
    cells[index] += row.minutes;
    minutesByDay.set(row.key, cells);
  }

  const rows = days.map((day) => {
    const cells = minutesByDay.get(day.key) ?? [];
    const row: Record<string, string | number> = {
      key: day.key,
      label: formatDayShort(day.key, locale),
      total: day.minutes,
    };
    series.forEach((_, index) => {
      const minutes = cells[index] ?? 0;
      row[`s${index}`] = hoursOf(minutes);
      row[`m${index}`] = minutes;
    });
    return row;
  });
  return { series, rows, projects: projectKeys.length };
}

/**
 * One bar of a ranked chart: its label and its value (hours, or a count). A time bar also carries the minutes and the entries
 * behind it, which its tooltip and its table show.
 */
export type RankedRow = {
  key: string;
  label: string;
  value: number;
  minutes?: number;
  entries?: number;
};

/** The bars of a time report grouped by one thing (a project, a person): the server's order, largest first, is kept. */
export function rankedFromTime(
  rows: TimeReportRow[],
  labelOf: (row: TimeReportRow) => string,
): RankedRow[] {
  return rows.map((row) => ({
    key: `${row.key}|${row.split_key ?? ''}`,
    label: labelOf(row),
    value: hoursOf(row.minutes),
    minutes: row.minutes,
    entries: row.entries,
  }));
}

/** One week of the ticket chart: the tickets created and resolved in it. */
export type WeekRow = {
  key: string;
  label: string;
  created: number;
  resolved: number;
};

/** The weeks of the ticket report, in the server's order (zero-filled, from the Monday of each week). */
export function weekRows(weeks: TicketWeek[], locale: string): WeekRow[] {
  return weeks.map((week) => ({
    key: week.week,
    label: formatDayShort(week.week, locale),
    created: week.created,
    resolved: week.resolved,
  }));
}
