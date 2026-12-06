import type { Page } from '@playwright/test';
import type {
  PortalSummaryDto,
  SummaryDto,
  TaskReportDto,
  TicketReportDto,
} from '../src/types/api';
import { SEED } from './support/accounts';
import { apiSignIn } from './support/api';
import { seedPassword } from './support/config';
import {
  addDays,
  apiGet,
  cardOf,
  countText,
  downloadBytes,
  figureOf,
  hoursNumber,
  hoursText,
  kpiValue,
  parseCsv,
  type Range,
  query,
  rankedText,
  responseText,
  stackedText,
  timeOf,
} from './support/reports';
import { expect, test } from './support/test';
import { capture, signIn } from './support/ui';

// The staff dashboard of milestone M4 (docs/milestones/M4-dashboard.md, App and Tests). Every flow reads the figures from the
// report API and compares them with the screen: the seeded data gives the same figures on every run of the same day, and a
// flow never writes anything. The range is the current week unless a flow changes it.

/** The heading of the staff home, which every flow waits for before it reads the screen. */
async function expectStaffHome(page: Page): Promise<void> {
  await expect(
    page.getByRole('heading', { name: `Hola, ${SEED.admin.name}`, exact: true }),
  ).toBeVisible();
}

test('the key figures and the charts of the default range equal the report API', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  // Without a range the server answers the current week, Monday to Sunday, in the caller's zone: the page's default range.
  const summary = await apiGet<SummaryDto>(request, token, '/api/v1/reports/summary');
  const range: Range = { from: summary.from, to: summary.to };
  const days = await timeOf(request, token, range, { group_by: 'day' });
  const split = await timeOf(request, token, range, { group_by: 'day', split_by: 'project' });
  const byProject = await timeOf(request, token, range, { group_by: 'project' });
  const byPerson = await timeOf(request, token, range, { group_by: 'user' });
  const billable = await timeOf(request, token, range, { group_by: 'project', billable: 'true' });
  const notBillable = await timeOf(request, token, range, {
    group_by: 'project',
    billable: 'false',
  });
  const tasks = await apiGet<TaskReportDto>(
    request,
    token,
    `/api/v1/reports/tasks?${query(range)}`,
  );
  // The seed writes time on every day of the range, so the ranked charts have rows to name.
  expect(byProject.rows.length).toBeGreaterThan(0);
  expect(byPerson.rows.length).toBeGreaterThan(0);

  await signIn(page, SEED.admin.email, seedPassword());
  await expectStaffHome(page);
  await expect(page.getByRole('combobox', { name: 'Período', exact: true })).toHaveText(
    'Esta semana',
  );

  // The headline tiles: time, tasks and tickets of the range (the current figures for today, this week and open tasks).
  await expect(kpiValue(page, 'Mis horas hoy')).toHaveText(hoursText(summary.my_minutes_today));
  await expect(kpiValue(page, 'Mis horas esta semana')).toHaveText(
    hoursText(summary.my_minutes_this_week),
  );
  await expect(kpiValue(page, 'Horas del equipo')).toHaveText(hoursText(summary.team_minutes));
  await expect(kpiValue(page, 'Horas facturables')).toHaveText(hoursText(summary.billable_minutes));
  await expect(kpiValue(page, 'Personas con tiempo')).toHaveText(
    countText(summary.people_with_time),
  );
  await expect(kpiValue(page, 'Tareas abiertas')).toHaveText(countText(summary.tasks.open_all));
  await expect(kpiValue(page, 'Tareas vencidas')).toHaveText(countText(summary.tasks.overdue_all));
  await expect(kpiValue(page, 'Tareas completadas')).toHaveText(
    countText(summary.tasks.completed_all),
  );
  await expect(kpiValue(page, 'Tickets creados')).toHaveText(countText(summary.tickets.created));
  await expect(kpiValue(page, 'Tickets resueltos')).toHaveText(countText(summary.tickets.resolved));
  await expect(kpiValue(page, 'Sin leer para mí')).toHaveText(
    countText(summary.tickets.unread_for_me),
  );
  await expect(kpiValue(page, 'Primera respuesta (mediana)')).toHaveText(
    responseText(summary.tickets.first_response.median_minutes),
  );
  await expect(kpiValue(page, 'Resolución (mediana)')).toHaveText(
    responseText(summary.tickets.resolution.median_minutes),
  );

  // The open tickets by status: the labels of the statuses, then their counts, in the server's order.
  const openLabels: Record<string, string> = {
    new: 'Nuevo',
    triaged: 'Revisado',
    in_progress: 'En curso',
    waiting_client: 'Esperando al cliente',
  };
  const openList = page.locator('section[aria-labelledby="dashboard-kpi-title"] dl').first();
  await expect(openList.locator('dt')).toHaveText(
    summary.tickets.open_by_status.map((item) => openLabels[item.status] ?? item.status),
  );
  await expect(openList.locator('dd')).toHaveText(
    summary.tickets.open_by_status.map((item) => countText(item.count)),
  );

  // The charts: each figure's description is the server's totals, in words.
  await expect(figureOf(page, 'Horas por día y proyecto')).toHaveAccessibleDescription(
    stackedText(days, split),
  );
  await expect(figureOf(page, 'Horas por proyecto')).toHaveAccessibleDescription(
    rankedText('Horas por proyecto.', byProject, (row) => `${row.key} · ${row.label}`),
  );
  await expect(figureOf(page, 'Horas por persona')).toHaveAccessibleDescription(
    rankedText('Horas por persona.', byPerson, (row) => row.label),
  );
  await expect(figureOf(page, 'Facturables frente a no facturables')).toHaveAccessibleDescription(
    `Horas del rango: ${hoursText(billable.totals.minutes)} facturables y ${hoursText(notBillable.totals.minutes)} no facturables.`,
  );
  await expect(
    figureOf(page, 'Tickets creados frente a resueltos por semana'),
  ).toHaveAccessibleDescription(
    `Tickets por semana. Creados en el rango: ${countText(summary.tickets.created)}. Resueltos: ${countText(summary.tickets.resolved)}.`,
  );

  // The overdue list: the server's rows, in its order (the list does not follow the range).
  const overdue = cardOf(page, 'Tareas vencidas').locator('tbody tr');
  await expect(overdue).toHaveCount(tasks.overdue.length);
  if (tasks.overdue.length > 0) {
    await expect(overdue.first()).toContainText(tasks.overdue[0].key);
  }

  await capture(page, '37-dashboard-default-range');
});

test('a new range and a project filter update the charts and the address', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  // The last thirty days end today, in the caller's zone, as the page counts them.
  const today = (await apiGet<SummaryDto>(request, token, '/api/v1/reports/summary')).today;
  const range: Range = { from: addDays(today, -29), to: today };

  await signIn(page, SEED.admin.email, seedPassword());
  await expectStaffHome(page);

  await page.getByRole('combobox', { name: 'Período', exact: true }).click();
  await page.getByRole('option', { name: 'Últimos 30 días', exact: true }).click();
  await expect(page).toHaveURL(/[?&]range=last-30(&|$)/);
  await expect(page.getByRole('combobox', { name: 'Período', exact: true })).toHaveText(
    'Últimos 30 días',
  );
  const days = await timeOf(request, token, range, { group_by: 'day' });
  const split = await timeOf(request, token, range, { group_by: 'day', split_by: 'project' });
  // Thirty days, zero-filled: every day of the range has a column, also the days without time.
  await expect(figureOf(page, 'Horas por día y proyecto')).toHaveAccessibleDescription(
    stackedText(days, split),
  );
  expect(days.rows.length).toBe(30);

  // The project filter: the address names the project, the time charts show only its hours.
  await page.getByRole('combobox', { name: 'Proyecto', exact: true }).click();
  await page.getByRole('option', { name: /^WEB · /u }).click();
  await expect(page).toHaveURL(/[?&]project=WEB(&|$)/);
  await expect(page).toHaveURL(/[?&]range=last-30(&|$)/);
  const webDays = await timeOf(request, token, range, { group_by: 'day', project: 'WEB' });
  const webSplit = await timeOf(request, token, range, {
    group_by: 'day',
    split_by: 'project',
    project: 'WEB',
  });
  const webProjects = await timeOf(request, token, range, { group_by: 'project', project: 'WEB' });
  expect(webProjects.rows.length).toBeGreaterThan(0);
  await expect(figureOf(page, 'Horas por día y proyecto')).toHaveAccessibleDescription(
    stackedText(webDays, webSplit),
  );
  await expect(figureOf(page, 'Horas por proyecto')).toHaveAccessibleDescription(
    rankedText('Horas por proyecto.', webProjects, (row) => `${row.key} · ${row.label}`),
  );

  await capture(page, '38-dashboard-filtered');
});

test('the headline cards follow the project filter and equal the filtered answer of the summary', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  // The current week, as the page starts with it, and the same week with the project WEB. The seed logs time on INT tasks today
  // too, so the filter changes the team's hours. The caller's own hours and unread count do not change with the filter.
  const everything = await apiGet<SummaryDto>(request, token, '/api/v1/reports/summary');
  const range: Range = { from: everything.from, to: everything.to };
  const web = await apiGet<SummaryDto>(
    request,
    token,
    `/api/v1/reports/summary?${query({ ...range, project: 'WEB' })}`,
  );
  expect(web.team_minutes).toBeLessThan(everything.team_minutes);
  expect(web.tickets.unread_for_me).toBe(everything.tickets.unread_for_me);

  await signIn(page, SEED.admin.email, seedPassword());
  await expectStaffHome(page);
  await expect(kpiValue(page, 'Horas del equipo')).toHaveText(hoursText(everything.team_minutes));

  await page.getByRole('combobox', { name: 'Proyecto', exact: true }).click();
  await page.getByRole('option', { name: /^WEB · /u }).click();
  await expect(page).toHaveURL(/[?&]project=WEB(&|$)/);

  // The cards of the range read the filtered answer, and the team's hours no longer show the unfiltered figure.
  await expect(kpiValue(page, 'Horas del equipo')).toHaveText(hoursText(web.team_minutes));
  await expect(kpiValue(page, 'Horas del equipo')).not.toHaveText(
    hoursText(everything.team_minutes),
  );
  await expect(kpiValue(page, 'Horas facturables')).toHaveText(hoursText(web.billable_minutes));
  await expect(kpiValue(page, 'Personas con tiempo')).toHaveText(countText(web.people_with_time));
  await expect(kpiValue(page, 'Tareas abiertas')).toHaveText(countText(web.tasks.open_all));
  await expect(kpiValue(page, 'Tareas vencidas')).toHaveText(countText(web.tasks.overdue_all));
  await expect(kpiValue(page, 'Tareas completadas')).toHaveText(countText(web.tasks.completed_all));
  await expect(kpiValue(page, 'Tickets creados')).toHaveText(countText(web.tickets.created));
  await expect(kpiValue(page, 'Tickets resueltos')).toHaveText(countText(web.tickets.resolved));
  await expect(kpiValue(page, 'Primera respuesta (mediana)')).toHaveText(
    responseText(web.tickets.first_response.median_minutes),
  );
  await expect(kpiValue(page, 'Resolución (mediana)')).toHaveText(
    responseText(web.tickets.resolution.median_minutes),
  );
  const openList = page.locator('section[aria-labelledby="dashboard-kpi-title"] dl').first();
  await expect(openList.locator('dd')).toHaveText(
    web.tickets.open_by_status.map((item) => countText(item.count)),
  );

  // The caller's own figures are the same as without the filter.
  await expect(kpiValue(page, 'Mis horas hoy')).toHaveText(hoursText(everything.my_minutes_today));
  await expect(kpiValue(page, 'Mis horas esta semana')).toHaveText(
    hoursText(everything.my_minutes_this_week),
  );
  await expect(kpiValue(page, 'Sin leer para mí')).toHaveText(
    countText(everything.tickets.unread_for_me),
  );

  await capture(page, '44-dashboard-cards-filtered');
});

test('the time CSV of the range has the header of the language, a byte order mark and one row per entry', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const summary = await apiGet<SummaryDto>(request, token, '/api/v1/reports/summary');
  const range: Range = { from: summary.from, to: summary.to };
  const time = await timeOf(request, token, range, { group_by: 'day' });

  await signIn(page, SEED.admin.email, seedPassword());
  await expectStaffHome(page);
  const saved = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Exportar CSV', exact: true }).click();
  const download = await saved;
  expect(download.suggestedFilename()).toBe(`time-report-${range.from}-${range.to}.csv`);

  const bytes = await downloadBytes(download);
  // A byte order mark first, so that the spreadsheet reads the accents; then the Spanish header with the semicolon.
  expect([...bytes.subarray(0, 3)]).toEqual([0xef, 0xbb, 0xbf]);
  const rows = parseCsv(bytes.subarray(3).toString('utf8'), ';');
  expect(rows[0]).toEqual([
    'Fecha',
    'Persona',
    'Cliente',
    'Proyecto',
    'Tarea',
    'Título de la tarea',
    'Minutos',
    'Facturable',
    'Nota',
  ]);

  // One row per counted entry: the same number as the report's totals, and the same minutes.
  const entries = rows.slice(1);
  expect(entries.length).toBe(time.totals.entries);
  expect(entries.every((row) => row.length === 9)).toBe(true);
  expect(entries.reduce((sum, row) => sum + Number(row[6]), 0)).toBe(time.totals.minutes);
  for (const row of entries) {
    expect(row[0]).toMatch(/^\d{4}-\d{2}-\d{2}$/u);
    expect(row[0] >= range.from && row[0] <= range.to).toBe(true);
    expect(['sí', 'no']).toContain(row[7]);
  }
});

test('a range without data says so on every chart and shows zero figures', async ({ page }) => {
  await signIn(page, SEED.admin.email, seedPassword());
  await expectStaffHome(page);

  await page.getByRole('combobox', { name: 'Período', exact: true }).click();
  await page.getByRole('option', { name: 'Personalizado', exact: true }).click();
  // 2001 is outside the seed, so no entry and no ticket falls in these seven days.
  await page.locator('#dashboard-from').fill('2001-03-05');
  await page.locator('#dashboard-to').fill('2001-03-11');
  await expect(page).toHaveURL(/[?&]from=2001-03-05(&|$)/);
  await expect(page).toHaveURL(/[?&]to=2001-03-11(&|$)/);

  await expect(kpiValue(page, 'Horas del equipo')).toHaveText(hoursText(0));
  await expect(kpiValue(page, 'Horas facturables')).toHaveText(hoursText(0));
  await expect(kpiValue(page, 'Personas con tiempo')).toHaveText('0');
  await expect(kpiValue(page, 'Tickets creados')).toHaveText('0');
  await expect(kpiValue(page, 'Tickets resueltos')).toHaveText('0');
  for (const title of [
    'Horas por día y proyecto',
    'Horas por proyecto',
    'Horas por persona',
    'Facturables frente a no facturables',
    'Tickets creados frente a resueltos por semana',
  ]) {
    await expect(
      cardOf(page, title).getByText('No hay datos en este rango.', { exact: true }),
    ).toBeVisible();
  }
  await capture(page, '39-dashboard-no-data');
});

test('a range the server would refuse is named, and no figure is asked for', async ({ page }) => {
  await signIn(page, SEED.admin.email, seedPassword());
  await expectStaffHome(page);

  const asked: string[] = [];
  page.on('request', (request) => {
    if (new URL(request.url()).pathname.startsWith('/api/v1/reports/')) {
      asked.push(request.url());
    }
  });

  // The page's own alert is the one with the message: Next.js keeps an empty alert region of its own on every page.
  const problem = (text: string) => page.getByRole('alert').filter({ hasText: text });

  await page.goto('/dashboard/?range=custom&from=2026-11-10&to=2026-11-01');
  await expect(problem('La fecha final es anterior a la inicial.')).toHaveText(
    'La fecha final es anterior a la inicial.',
  );
  await expect(page.getByRole('heading', { name: 'Indicadores', exact: true })).toHaveCount(0);

  await page.goto('/dashboard/?range=custom&from=2001-01-01&to=2002-12-31');
  await expect(problem('Un rango admite como mucho 366 días.')).toHaveText(
    'Un rango admite como mucho 366 días.',
  );
  await expect(page.getByRole('heading', { name: 'Indicadores', exact: true })).toHaveCount(0);

  expect(asked).toEqual([]);
});

test('each ranked chart and the task chart have a table view that holds every value', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const summary = await apiGet<SummaryDto>(request, token, '/api/v1/reports/summary');
  const range: Range = { from: summary.from, to: summary.to };
  const people = await timeOf(request, token, range, { group_by: 'user' });
  const tasks = await apiGet<TaskReportDto>(
    request,
    token,
    `/api/v1/reports/tasks?${query(range)}`,
  );
  const tickets = await apiGet<TicketReportDto>(
    request,
    token,
    `/api/v1/reports/tickets?${query(range)}`,
  );

  await signIn(page, SEED.admin.email, seedPassword());
  await expectStaffHome(page);

  const personCard = cardOf(page, 'Horas por persona');
  await personCard.getByRole('button', { name: 'Ver como tabla', exact: true }).click();
  await expect(
    personCard.getByRole('button', { name: 'Ver gráfico', exact: true }),
  ).toHaveAttribute('aria-pressed', 'true');
  const personRows = page
    .getByRole('table', { name: 'Horas por persona', exact: true })
    .locator('tbody tr');
  await expect(personRows).toHaveCount(people.rows.length);
  for (const [index, row] of people.rows.entries()) {
    await expect(personRows.nth(index).locator('td')).toHaveText([
      row.label,
      hoursNumber(row.minutes),
      countText(row.minutes),
      countText(row.entries),
    ]);
  }
  await personCard.getByRole('button', { name: 'Ver gráfico', exact: true }).click();
  await expect(figureOf(page, 'Horas por persona')).toBeVisible();

  const taskCard = cardOf(page, 'Tareas por estado');
  await taskCard.getByRole('button', { name: 'Ver como tabla', exact: true }).click();
  const statusRows = page
    .getByRole('table', { name: 'Tareas por estado', exact: true })
    .locator('tbody tr');
  await expect(statusRows).toHaveCount(tasks.by_status.length);
  for (const [index, item] of tasks.by_status.entries()) {
    await expect(statusRows.nth(index).locator('td').nth(1)).toHaveText(countText(item.count));
  }

  // The weekly tickets: the table has a row per week of the range, with the created and the resolved tickets of that week.
  const ticketsCard = cardOf(page, 'Tickets creados frente a resueltos por semana');
  await ticketsCard.getByRole('button', { name: 'Ver como tabla', exact: true }).click();
  const weekRows = page
    .getByRole('table', { name: 'Tickets creados frente a resueltos por semana', exact: true })
    .locator('tbody tr');
  await expect(weekRows).toHaveCount(tickets.per_week.length);
  for (const [index, week] of tickets.per_week.entries()) {
    await expect(weekRows.nth(index).locator('td')).toHaveText([
      /\S/u,
      countText(week.created),
      countText(week.resolved),
    ]);
  }
  await ticketsCard.getByRole('button', { name: 'Ver gráfico', exact: true }).click();
  await expect(figureOf(page, 'Tickets creados frente a resueltos por semana')).toBeVisible();
});

test('an overdue task opens its sheet, and the range stays in the address', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const tasks = await apiGet<TaskReportDto>(request, token, '/api/v1/reports/tasks');
  // The seed holds overdue tasks (WEB-6 and the others), so the list has a row to open.
  expect(tasks.overdue.length).toBeGreaterThan(0);
  const key = tasks.overdue[0].key;

  await signIn(page, SEED.admin.email, seedPassword());
  await expectStaffHome(page);
  await page.goto('/dashboard/?range=last-30');
  await expectStaffHome(page);

  await cardOf(page, 'Tareas vencidas').getByRole('link', { name: key, exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`[?&]task=${key}(&|$)`));
  await expect(page).toHaveURL(/[?&]range=last-30(&|$)/);
  await expect(page.getByRole('dialog', { name: `Tarea ${key}`, exact: true })).toBeVisible();
});

test('the dashboard fits a phone screen without sideways scrolling', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await signIn(page, SEED.admin.email, seedPassword());
  await expectStaffHome(page);
  await expect(figureOf(page, 'Horas por día y proyecto')).toBeVisible();

  const widths = await page.evaluate(() => ({
    client: document.documentElement.clientWidth,
    scroll: document.documentElement.scrollWidth,
  }));
  expect(widths.scroll).toBeLessThanOrEqual(widths.client);
  await capture(page, '40-dashboard-phone');
});

test.describe('in the dark scheme', () => {
  test.use({ colorScheme: 'dark' });

  test('the default range reads on the dark surface with the same figures', async ({
    page,
    request,
  }) => {
    const token = await apiSignIn(request, SEED.admin.email, seedPassword());
    const summary = await apiGet<SummaryDto>(request, token, '/api/v1/reports/summary');
    const range: Range = { from: summary.from, to: summary.to };
    const days = await timeOf(request, token, range, { group_by: 'day' });
    const split = await timeOf(request, token, range, { group_by: 'day', split_by: 'project' });

    await signIn(page, SEED.admin.email, seedPassword());
    await expectStaffHome(page);
    // The page follows the system scheme: the root carries the dark class, and the figures are the server's as in the light scheme.
    await expect(page.locator('html')).toHaveClass(/(^|\s)dark(\s|$)/);
    await expect(kpiValue(page, 'Horas del equipo')).toHaveText(hoursText(summary.team_minutes));
    await expect(figureOf(page, 'Horas por día y proyecto')).toHaveAccessibleDescription(
      stackedText(days, split),
    );
    await capture(page, '41-dashboard-dark');
  });
});

test('the portal home counters equal the portal summary of the client', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
  const summary = await apiGet<PortalSummaryDto>(request, token, '/api/v1/portal/summary');
  const resolved = summary.by_status.find((item) => item.status === 'resolved')?.count ?? 0;

  await signIn(page, SEED.acmeUser.email, seedPassword());
  await expect(page.getByRole('heading', { name: `Hola, ${SEED.acmeUser.name}` })).toBeVisible();
  // The counters show the server's numbers as they are (no grouping), so the text holds the plain figure.
  await expect(page.getByRole('link', { name: /^Abiertos/ })).toContainText(String(summary.open));
  await expect(page.getByRole('link', { name: /^Esperando tu respuesta/ })).toContainText(
    String(summary.waiting_on_client),
  );
  await expect(page.getByRole('link', { name: /^Resueltos/ })).toContainText(String(resolved));
  await capture(page, '43-portal-home-counters');
});
