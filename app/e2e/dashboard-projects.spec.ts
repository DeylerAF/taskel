import type { ProjectDto, TaskDto, TimeEntryDto } from '../src/types/api';
import { SEED } from './support/accounts';
import { apiSignIn } from './support/api';
import { seedPassword } from './support/config';
import {
  addDays,
  apiPost,
  cardOf,
  figureOf,
  hoursNumber,
  type Range,
  rankedText,
  stackedText,
  timeOf,
} from './support/reports';
import { expect, test } from './support/test';
import { capture, signIn } from './support/ui';

// The path of more than eight projects on the staff dashboard (docs/milestones/M4-dashboard.md, App, M4-C open point 3; and
// docs/milestones/M6-assistant.md, item 9). The flow writes nine projects, a task in each and time on days of its own range,
// through the API. In the range, the eight projects with the most hours take the colour slots, in key order, and the rest are
// drawn together as one series, "other". The first project by key has the fewest hours, so it is the one drawn as "other", and
// the largest one, which comes last by key, keeps a colour. The table holds the eight as columns, then one column for the
// other projects, then the day totals.

/** The colour slots of the categorical palette (`SERIES_SLOTS` in app/src/lib/reports/palette.ts). */
const SLOTS = 8;
/** Nine projects: one more than the slots, so the path past them runs whatever the other projects of the database are. */
const PROJECTS = 9;
/** A Monday to a Sunday of 2025, before any day the seed writes, so the flow's time stays out of every other range. */
const RANGE: Range = { from: '2025-03-03', to: '2025-03-09' };

/** The key of the project at `index` (0 to 8) of the flow. */
function keyOf(index: number): string {
  return `OTH${String(index + 1).padStart(2, '0')}`;
}

/** The minutes the flow books on the project at `index`: a first entry of `30 + 15 × index` and a second one of 45. */
function minutesOf(index: number): number {
  return 30 + 15 * index + 45;
}

/** The order of the keys, as the page sorts them: by their text. */
function byKey(first: string, second: string): number {
  return first < second ? -1 : first > second ? 1 : 0;
}

test('more than eight projects: the eight with the most hours keep a colour, the rest are drawn together as other', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());

  // The flow's own data: a project, one task in it, and two time entries on days of the range.
  for (let index = 0; index < PROJECTS; index += 1) {
    const key = keyOf(index);
    await apiPost<ProjectDto>(
      request,
      token,
      '/api/v1/projects',
      { key, name: `Other project ${index + 1}` },
      201,
    );
    const task = await apiPost<TaskDto>(
      request,
      token,
      '/api/v1/tasks',
      { project: key, title: `Work of ${key}` },
      201,
    );
    await apiPost<TimeEntryDto>(
      request,
      token,
      '/api/v1/time-entries',
      {
        task: task.key,
        date: addDays(RANGE.from, index % 7),
        minutes: 30 + 15 * index,
        billable: index % 2 === 0,
      },
      201,
    );
    await apiPost<TimeEntryDto>(
      request,
      token,
      '/api/v1/time-entries',
      {
        task: task.key,
        date: addDays(RANGE.from, (index + 3) % 7),
        minutes: 45,
        billable: index % 3 === 0,
      },
      201,
    );
  }

  // The expected figures, from the report API. The rule of the page: the eight projects with the most minutes take the slots, in
  // key order; the rest are "other" (docs/milestones/M6-assistant.md, item 9).
  const days = await timeOf(request, token, RANGE, { group_by: 'day' });
  const split = await timeOf(request, token, RANGE, { group_by: 'day', split_by: 'project' });
  const byProject = await timeOf(request, token, RANGE, { group_by: 'project' });

  // The precondition: the range holds more projects than there are slots, and the flow's own totals are as it booked them.
  expect(byProject.rows.length).toBeGreaterThan(SLOTS);
  const minutesByKey = new Map(byProject.rows.map((row) => [row.key, row.minutes] as const));
  for (let index = 0; index < PROJECTS; index += 1) {
    expect(minutesByKey.get(keyOf(index))).toBe(minutesOf(index));
  }
  const largest = [...byProject.rows]
    .sort((first, second) => second.minutes - first.minutes || byKey(first.key, second.key))
    .slice(0, SLOTS)
    .map((row) => row.key);
  const colouredKeys = [...largest].sort(byKey);
  const otherKeys = byProject.rows
    .map((row) => row.key)
    .filter((key) => !colouredKeys.includes(key))
    .sort(byKey);
  // The flow's design: the first project by key is the one with the fewest hours, so it is drawn as "other"; the rest keep a colour.
  expect(otherKeys).toEqual([keyOf(0)]);
  expect(colouredKeys).toEqual(Array.from({ length: SLOTS }, (_, slot) => keyOf(slot + 1)));

  // The names of the series, as the split rows give them, and the colour slot of each coloured project.
  const names = new Map<string, string>();
  for (const row of split.rows) {
    if (row.split_key !== null && !names.has(row.split_key)) {
      names.set(row.split_key, row.split_label ?? row.split_key);
    }
  }
  const seriesName = (key: string) => `${key} · ${names.get(key) ?? key}`;
  const slotOf = new Map(colouredKeys.map((key, slot) => [key, slot] as const));

  // The minutes of each project on each day, and the minutes of the other projects on each day.
  const minutesOn = (day: string, key: string) =>
    split.rows
      .filter((row) => row.key === day && row.split_key === key)
      .reduce((sum, row) => sum + row.minutes, 0);
  const otherMinutesOn = (day: string) =>
    otherKeys.reduce((sum, key) => sum + minutesOn(day, key), 0);

  await signIn(page, SEED.admin.email, seedPassword());
  await expect(
    page.getByRole('heading', { name: `Hola, ${SEED.admin.name}`, exact: true }),
  ).toBeVisible();
  await page.goto(`/dashboard/?range=custom&from=${RANGE.from}&to=${RANGE.to}`);
  await expect(page.getByRole('heading', { name: 'Indicadores', exact: true })).toBeVisible();
  await expect(page.getByRole('combobox', { name: 'Período', exact: true })).toHaveText(
    'Personalizado',
  );

  // The stacked chart: its summary counts every project, the other ones included, and the day totals are the server's.
  await expect(figureOf(page, 'Horas por día y proyecto')).toHaveAccessibleDescription(
    stackedText(days, split),
  );

  // The legend: one entry per coloured project, then one entry for the other projects, each with its colour slot or the grey.
  const legend = page.getByRole('list', { name: 'Horas por día y proyecto', exact: true });
  await expect(legend.getByRole('listitem')).toHaveText([
    ...colouredKeys.map(seriesName),
    'Otros proyectos',
  ]);
  for (const [index, key] of colouredKeys.entries()) {
    const swatch = legend.getByRole('listitem').nth(index).locator('span[aria-hidden="true"]');
    await expect(swatch).toHaveAttribute(
      'style',
      new RegExp(`var\\(--viz-series-${(slotOf.get(key) ?? 0) + 1}\\)`),
    );
  }
  await expect(
    legend.getByRole('listitem').nth(colouredKeys.length).locator('span[aria-hidden="true"]'),
  ).toHaveAttribute('style', /var\(--viz-other\)/);

  // The table view holds the eight projects as columns, the other projects as one column, and every day with its total.
  const stacked = cardOf(page, 'Horas por día y proyecto');
  await stacked.getByRole('button', { name: 'Ver como tabla', exact: true }).click();
  const table = page.getByRole('table', { name: 'Horas por día y proyecto', exact: true });
  await expect(table.locator('thead th')).toHaveText([
    'Día',
    ...colouredKeys.map(seriesName),
    'Otros proyectos',
    'Total',
  ]);
  const rows = table.locator('tbody tr');
  await expect(rows).toHaveCount(days.rows.length);
  for (const [index, day] of days.rows.entries()) {
    const cells = rows.nth(index).locator('td');
    // The first cell is the day's label; the figures follow in the order of the header.
    const figures = [
      ...colouredKeys.map((key) => hoursNumber(minutesOn(day.key, key))),
      hoursNumber(otherMinutesOn(day.key)),
      hoursNumber(day.minutes),
    ];
    await expect(cells).toHaveCount(figures.length + 1);
    for (const [column, figure] of figures.entries()) {
      await expect(cells.nth(column + 1)).toHaveText(figure);
    }
  }
  await stacked.getByRole('button', { name: 'Ver gráfico', exact: true }).click();
  await expect(figureOf(page, 'Horas por día y proyecto')).toBeVisible();

  // The ranked chart of the projects names the largest of the nine, with the server's total.
  await expect(figureOf(page, 'Horas por proyecto')).toHaveAccessibleDescription(
    rankedText('Horas por proyecto.', byProject, (row) => `${row.key} · ${row.label}`),
  );

  await capture(page, '42-dashboard-many-projects');
});
