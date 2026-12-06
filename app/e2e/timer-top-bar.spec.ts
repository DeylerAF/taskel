import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { apiCreateTask, pickTask, randomProjectKey, stopRunningTimer } from './support/work';
import { signIn } from './support/ui';

// The top-bar timer of milestone M3-0 (docs/milestones/M3-tickets.md, carried over from M2). A start that the server refuses says
// why, and the top bar asks for the running timer again when the window regains focus and once a minute. The timer that another
// device starts is started through the API, so the page does not know it until it asks again.

test('a start refused because a timer already runs names the timer that runs', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  await stopRunningTimer(request, adminToken);
  const wanted = await apiCreateTask(request, adminToken, {
    project: 'INT',
    title: `Tarea elegida ${suffix}`,
  });
  const running = await apiCreateTask(request, adminToken, {
    project: 'INT',
    title: `Tarea en marcha ${suffix}`,
  });

  await signIn(page, SEED.admin.email, seedPassword());
  await page.getByRole('button', { name: 'Iniciar temporizador', exact: true }).click();
  const picker = page.getByRole('dialog', { name: 'Iniciar un temporizador', exact: true });
  await expect(picker).toBeVisible();

  // Another device starts a timer while this picker is open.
  const started = await request.post('/api/v1/timer/start', {
    data: { task: running.key },
    headers: bearer(adminToken),
  });
  expect(started.status()).toBe(201);

  await pickTask(picker, `Tarea elegida ${suffix}`, wanted.key);
  await expect(
    page.getByText(
      `Ya hay un temporizador en marcha en ${running.key}. Deténlo antes de iniciar otro.`,
      { exact: true },
    ),
  ).toBeVisible();
  // The top bar shows the timer that runs now.
  await expect(page.getByRole('group', { name: 'Temporizador', exact: true })).toContainText(
    running.key,
  );
  await stopRunningTimer(request, adminToken);
});

test('a start refused because the project was archived while the picker was open says so', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  await stopRunningTimer(request, adminToken);
  const key = randomProjectKey();
  const created = await request.post('/api/v1/projects', {
    data: { key, name: `Proyecto ${suffix}` },
    headers: bearer(adminToken),
  });
  expect(created.status()).toBe(201);
  const title = `Tarea archivada ${suffix}`;
  const task = await apiCreateTask(request, adminToken, { project: key, title });

  await signIn(page, SEED.admin.email, seedPassword());
  await page.getByRole('button', { name: 'Iniciar temporizador', exact: true }).click();
  const picker = page.getByRole('dialog', { name: 'Iniciar un temporizador', exact: true });
  await expect(picker).toBeVisible();
  await picker.getByLabel('Buscar tarea', { exact: true }).fill(title);
  const row = picker
    .getByRole('list', { name: 'Tareas', exact: true })
    .getByRole('button', { name: new RegExp(`^${task.key}\\b`) });
  await expect(row).toBeVisible();

  // The project is archived after the picker listed it, so the server refuses the start.
  const archived = await request.patch(`/api/v1/projects/${key}`, {
    data: { is_archived: true },
    headers: bearer(adminToken),
  });
  expect(archived.status()).toBe(200);
  await row.click();
  await expect(
    page.getByText('El proyecto de esta tarea está archivado, así que no admite tiempo nuevo.', {
      exact: true,
    }),
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Iniciar temporizador', exact: true }),
  ).toBeVisible();
});

test('the top bar asks for the running timer again when the window regains focus', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  await stopRunningTimer(request, adminToken);
  const task = await apiCreateTask(request, adminToken, {
    project: 'INT',
    title: `Foco ${suffix}`,
  });

  await signIn(page, SEED.admin.email, seedPassword());
  await expect(
    page.getByRole('button', { name: 'Iniciar temporizador', exact: true }),
  ).toBeVisible();

  const started = await request.post('/api/v1/timer/start', {
    data: { task: task.key },
    headers: bearer(adminToken),
  });
  expect(started.status()).toBe(201);
  // The window regains focus: the page's focus listener asks the server again.
  await page.evaluate(() => {
    window.dispatchEvent(new Event('visibilitychange'));
  });
  await expect(page.getByRole('group', { name: 'Temporizador', exact: true })).toContainText(
    task.key,
  );
  await stopRunningTimer(request, adminToken);
});

test('the top bar asks for the running timer once a minute', async ({ page, request }) => {
  const suffix = uniqueSuffix();
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  await stopRunningTimer(request, adminToken);
  const task = await apiCreateTask(request, adminToken, {
    project: 'INT',
    title: `Minuto ${suffix}`,
  });

  // The page's timers run on a clock that the test moves on: a minute passes in one step.
  await page.clock.install();
  await signIn(page, SEED.admin.email, seedPassword());
  await expect(
    page.getByRole('button', { name: 'Iniciar temporizador', exact: true }),
  ).toBeVisible();

  const started = await request.post('/api/v1/timer/start', {
    data: { task: task.key },
    headers: bearer(adminToken),
  });
  expect(started.status()).toBe(201);
  await page.clock.fastForward(60_000);
  await expect(page.getByRole('group', { name: 'Temporizador', exact: true })).toContainText(
    task.key,
  );
  await stopRunningTimer(request, adminToken);
});
