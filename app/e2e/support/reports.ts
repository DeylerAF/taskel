import fs from 'node:fs';
import type { APIRequestContext, Download, Locator, Page } from '@playwright/test';
import { expect } from '@playwright/test';
import type { TimeReportDto, TimeReportRow } from '../../src/types/api';
import { bearer } from './api';

// Helpers of the dashboard flows of milestone M4 (docs/milestones/M4-dashboard.md, Tests). The server's answers are the control:
// a flow reads the report it expects from the API, then reads the screen and compares the two. The labels are the Spanish
// texts of app/src/messages/es.json, the language every new browser context starts with.

/** A GET of the API as `token` signs in. The answer must be 200, and its body is returned. */
export async function apiGet<T>(
  request: APIRequestContext,
  token: string,
  path: string,
): Promise<T> {
  const response = await request.get(path, { headers: bearer(token) });
  expect(response.status(), `GET ${path}`).toBe(200);
  return (await response.json()) as T;
}

/** A POST of the API as `token` signs in. The answer must have `status` (201 for a creation), and its body is returned. */
export async function apiPost<T>(
  request: APIRequestContext,
  token: string,
  path: string,
  data: unknown,
  status: number,
): Promise<T> {
  const response = await request.post(path, { data, headers: bearer(token) });
  if (response.status() !== status) {
    throw new Error(
      `POST ${path}: expected HTTP ${status}, got ${response.status()}: ${await response.text()}`,
    );
  }
  return (await response.json()) as T;
}

/** A range of days, both ends included. */
export type Range = { from: string; to: string };

/** The time of a range, grouped and split as `extra` names (`GET /reports/time`). */
export function timeOf(
  request: APIRequestContext,
  token: string,
  range: Range,
  extra: Record<string, string | undefined>,
): Promise<TimeReportDto> {
  return apiGet<TimeReportDto>(
    request,
    token,
    `/api/v1/reports/time?${query({ ...range, ...extra })}`,
  );
}

/** The query string of `params`, leaving out the parameters that are `undefined`. */
export function query(params: Record<string, string | undefined>): string {
  const search = new URLSearchParams();
  for (const [name, value] of Object.entries(params)) {
    if (value !== undefined) {
      search.set(name, value);
    }
  }
  return search.toString();
}

/** A day (`YYYY-MM-DD`) moved by `days` calendar days. The arithmetic is on UTC days, so no zone takes part. */
export function addDays(day: string, days: number): string {
  const date = new Date(`${day}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + days);
  return date.toISOString().slice(0, 10);
}

const SPANISH_HOURS = new Intl.NumberFormat('es', {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});
const SPANISH_COUNT = new Intl.NumberFormat('es');

/** Minutes as the dashboard writes hours: `750` is `12,5 h`. */
export function hoursText(minutes: number): string {
  return `${SPANISH_HOURS.format(minutes / 60)} h`;
}

/** Minutes as hours without the unit, the way the tables write them: `750` is `12,5`. */
export function hoursNumber(minutes: number): string {
  return SPANISH_HOURS.format(minutes / 60);
}

/** A whole count as the dashboard writes it. */
export function countText(value: number): string {
  return SPANISH_COUNT.format(value);
}

/** A response time as the tiles write it: `No data` when there is no median, otherwise `45 min`, `2 h` or `2 h 30 min`. */
export function responseText(minutes: number | null): string {
  if (minutes === null) {
    return 'Sin datos';
  }
  const whole = Math.round(minutes);
  const hours = Math.floor(whole / 60);
  const rest = whole % 60;
  if (hours === 0) {
    return `${rest} min`;
  }
  return rest === 0 ? `${hours} h` : `${hours} h ${rest} min`;
}

/** The value of a headline tile: the second paragraph of the card whose label is `label` (the label is the first). */
export function kpiValue(page: Page, label: string): Locator {
  return page
    .locator('section[aria-labelledby="dashboard-kpi-title"] [data-slot="card"]', {
      has: page.getByText(label, { exact: true }),
    })
    .locator('p')
    .nth(1);
}

/** The card of a chart or a list, by its title: the card that holds a heading with that text. */
export function cardOf(page: Page, title: string): Locator {
  return page.locator('[data-slot="card"]', {
    has: page.getByRole('heading', { name: title, exact: true }),
  });
}

/** The picture of a chart: the figure its title labels. Its description holds the figures in words. */
export function figureOf(page: Page, title: string): Locator {
  return page.getByRole('figure', { name: title, exact: true });
}

/**
 * Reads the rows of a CSV text. A cell may hold the separator, a line break or a doubled quote inside its quotes (RFC 4180),
 * and rows end in CRLF or LF. The text is taken as it is: a byte order mark must already be removed.
 */
export function parseCsv(text: string, separator: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = '';
  let quoted = false;
  for (let index = 0; index < text.length; index += 1) {
    const char = text[index];
    if (quoted) {
      if (char === '"' && text[index + 1] === '"') {
        cell += '"';
        index += 1;
      } else if (char === '"') {
        quoted = false;
      } else {
        cell += char;
      }
    } else if (char === '"') {
      quoted = true;
    } else if (char === separator) {
      row.push(cell);
      cell = '';
    } else if (char === '\r' && text[index + 1] === '\n') {
      row.push(cell);
      rows.push(row);
      row = [];
      cell = '';
      index += 1;
    } else if (char === '\n') {
      row.push(cell);
      rows.push(row);
      row = [];
      cell = '';
    } else {
      cell += char;
    }
  }
  if (cell !== '' || row.length > 0) {
    row.push(cell);
    rows.push(row);
  }
  return rows;
}

/** The bytes of a finished download, read from the file the browser saved. It fails when the download did not finish. */
export async function downloadBytes(download: Download): Promise<Buffer> {
  const file = await download.path();
  if (!file) {
    const reason = await download.failure();
    throw new Error(`the download ${download.suggestedFilename()} did not finish: ${reason}`);
  }
  return fs.readFileSync(file);
}

/** The stacked chart's summary, as the page writes it: the range total, the days and the projects with time. */
export function stackedText(days: TimeReportDto, split: TimeReportDto): string {
  const projects = new Set(
    split.rows.flatMap((row) => (row.split_key === null ? [] : [row.split_key])),
  );
  return `Horas por día, apiladas por proyecto. Total del rango: ${hoursText(days.totals.minutes)}. Días: ${countText(days.rows.length)}. Proyectos: ${countText(projects.size)}.`;
}

/** The summary of a ranked chart: its lead, the range total, and the largest row with its own hours. */
export function rankedText(
  lead: string,
  report: TimeReportDto,
  labelOf: (row: TimeReportRow) => string,
): string {
  const top = report.rows[0];
  if (!top) {
    throw new Error(`the report of "${lead}" has no row to name`);
  }
  return `${lead} Total del rango: ${hoursText(report.totals.minutes)}. Mayor: ${labelOf(top)}, con ${hoursText(top.minutes)}.`;
}
