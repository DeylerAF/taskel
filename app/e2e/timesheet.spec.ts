import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiFindUser, apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import {
  apiCreateTask,
  apiLogTime,
  apiTimeEntriesOf,
  pickTask,
  stopRunningTimer,
} from './support/work';
import { capture, mainNavigation, signIn } from './support/ui';

// The time flows of milestone M2 (docs/milestones/M2-work-and-mcp.md, Tests): the timer from the top bar, the entries of the
// timesheet, and what a member may change of a teammate's time. Every task is created for its test, so the entries are
// found by a title nothing else uses.

test('the timer starts from the top bar, stops, and its entry shows in the timesheet', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const title = `Temporizador ${suffix}`;
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  await stopRunningTimer(request, adminToken);
  const task = await apiCreateTask(request, adminToken, { project: 'INT', title });

  await signIn(page, SEED.admin.email, seedPassword());
  await page.getByRole('button', { name: 'Iniciar temporizador', exact: true }).click();
  const picker = page.getByRole('dialog', { name: 'Iniciar un temporizador', exact: true });
  await expect(picker).toBeVisible();
  await pickTask(picker, title, task.key);
  await expect(page.getByText('Temporizador iniciado.', { exact: true })).toBeVisible();

  // The top bar shows the running task and its elapsed time, with a stop button.
  const running = page.getByRole('group', { name: 'Temporizador', exact: true });
  await expect(running).toContainText(task.key);
  await running.getByRole('button', { name: 'Detener temporizador', exact: true }).click();
  await expect(page.getByText('Temporizador detenido.', { exact: true })).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Iniciar temporizador', exact: true }),
  ).toBeVisible();

  // The timesheet holds the finished entry on the day it started: one minute, the least a stop records.
  await mainNavigation(page).getByRole('link', { name: 'Tiempo', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Tiempo', exact: true, level: 1 })).toBeVisible();
  const entry = page.getByRole('main').locator('li').filter({ hasText: title });
  await expect(entry).toHaveCount(1);
  await expect(entry).toContainText(task.key);
  await expect(entry).toContainText('1 min');
  await expect(entry.getByText('En curso', { exact: true })).toHaveCount(0);
  await capture(page, '22-timesheet');

  // The task page counts the same single entry, in the singular.
  await page.goto(`/tasks/view/?key=${task.key}`);
  await expect(
    page.getByText('1 min registrados · 1 entrada de tiempo', { exact: true }),
  ).toBeVisible();
});

test('a member adds a manual entry, corrects it and removes it', async ({ page, request }) => {
  const suffix = uniqueSuffix();
  const title = `Entrada manual ${suffix}`;
  const note = `Revisión del tablero ${suffix}`;
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  const task = await apiCreateTask(request, adminToken, { project: 'WEB', title });

  await signIn(page, SEED.member.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Tiempo', exact: true }).click();
  await page.getByRole('main').getByRole('button', { name: 'Añadir tiempo', exact: true }).click();

  // The day is today, the page's default, so the entry is in the week on screen.
  const adding = page.getByRole('dialog', { name: 'Añadir tiempo', exact: true });
  await pickTask(adding, title, task.key);
  await adding.getByLabel('Minutos', { exact: true }).fill('45');
  await adding.getByLabel('Hora de inicio (opcional)', { exact: true }).fill('10:30');
  await adding.getByLabel('Nota', { exact: true }).fill(note);
  await adding.getByRole('button', { name: 'Añadir tiempo', exact: true }).click();
  await expect(page.getByText('Tiempo registrado.', { exact: true })).toBeVisible();
  await expect(adding).toHaveCount(0);

  const entry = page.getByRole('main').locator('li').filter({ hasText: note });
  await expect(entry).toContainText('45 min');
  await capture(page, '23-timesheet-manual');

  // The entry is corrected to an hour; the start time it had stays.
  await page.getByRole('button', { name: `Editar ${task.key}`, exact: true }).click();
  const editing = page.getByRole('dialog', { name: 'Editar entrada de tiempo', exact: true });
  await expect(editing.getByLabel('Hora de inicio', { exact: true })).toHaveValue('10:30');
  await editing.getByLabel('Minutos', { exact: true }).fill('60');
  await editing.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(page.getByText('Entrada guardada.', { exact: true })).toBeVisible();
  await expect(entry).toContainText('1 h');

  // Removing it asks first, and the entry leaves the timesheet.
  await page.getByRole('button', { name: `Eliminar ${task.key}`, exact: true }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Eliminar', exact: true })
    .click();
  await expect(page.getByText('Entrada eliminada.', { exact: true })).toBeVisible();
  await expect(entry).toHaveCount(0);
});

test("a member reads a teammate's week without any change, and the server refuses the change", async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const note = `Entrada del administrador ${suffix}`;

  await signIn(page, SEED.member.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Tiempo', exact: true }).click();
  const days = page.locator('section[data-day]');
  await expect(days).toHaveCount(7);
  // The teammate's entry goes on the first day of the week on screen, so the member's view of that week shows it.
  const monday = await days.first().getAttribute('data-day');
  if (!monday) {
    throw new Error('the timesheet has no day to write on');
  }

  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  const task = await apiCreateTask(request, adminToken, {
    project: 'INT',
    title: `Equipo ${suffix}`,
  });
  await apiLogTime(request, adminToken, { task: task.key, date: monday, minutes: 30, note });

  await page.reload();
  await expect(days).toHaveCount(7);
  await page.locator('#timesheet-person').click();
  await page.getByRole('option', { name: SEED.admin.name, exact: true }).click();

  const main = page.getByRole('main');
  const entry = main.locator('li').filter({ hasText: note });
  await expect(entry).toContainText('30 min');
  await expect(
    main.getByText('Solo los administradores modifican las entradas de otras personas.', {
      exact: true,
    }),
  ).toBeVisible();
  await expect(main.getByRole('button', { name: 'Añadir tiempo', exact: true })).toHaveCount(0);
  await expect(main.getByRole('button', { name: /^Editar / })).toHaveCount(0);
  await expect(main.getByRole('button', { name: /^Eliminar / })).toHaveCount(0);
  await capture(page, '36-timesheet-teammate');

  // The server gives the same answer to the member: the teammate's entry cannot be changed or removed.
  const memberToken = await apiSignIn(request, SEED.member.email, seedPassword());
  const teammate = await apiFindUser(request, memberToken, SEED.admin.email);
  const listed = await apiTimeEntriesOf(request, memberToken, teammate.id, task.key);
  expect(listed.items).toHaveLength(1);
  const id = listed.items[0].id;

  const changed = await request.patch(`/api/v1/time-entries/${id}`, {
    data: { minutes: 5 },
    headers: bearer(memberToken),
  });
  expect(changed.status()).toBe(403);
  expect(((await changed.json()) as { error: { code: string } }).error.code).toBe('forbidden');

  const removed = await request.delete(`/api/v1/time-entries/${id}`, {
    headers: bearer(memberToken),
  });
  expect(removed.status()).toBe(403);
});
