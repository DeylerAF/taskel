import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { card, column, dragCardTo, randomProjectKey } from './support/work';
import { capture, mainNavigation, signIn } from './support/ui';

// The board flow of milestone M2 (docs/milestones/M2-work-and-mcp.md, Tests): a staff member creates a project, creates
// its tasks, and moves one of them across the board with the pointer. The API only reads back what the flow changed.

test('a staff member creates a project and its tasks, and moves a task across the board', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const key = randomProjectKey();
  const projectName = `Proyecto ${suffix}`;
  const firstTitle = `Primera tarea ${suffix}`;
  const secondTitle = `Segunda tarea ${suffix}`;
  const first = `${key}-1`;

  await signIn(page, SEED.admin.email, seedPassword());

  // A new project opens on its own board, and its columns hold no task yet.
  await mainNavigation(page).getByRole('link', { name: 'Proyectos', exact: true }).click();
  await page.getByRole('button', { name: 'Nuevo proyecto', exact: true }).click();
  await page.getByRole('dialog').getByLabel('Clave', { exact: true }).fill(key);
  await page.getByRole('dialog').getByLabel('Nombre', { exact: true }).fill(projectName);
  await page.getByRole('dialog').getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`/projects/view/\\?key=${key}$`));
  await expect(
    page.getByRole('heading', { name: projectName, exact: true, level: 1 }),
  ).toBeVisible();
  await expect(column(page, 'todo').getByText('Sin tareas.', { exact: true })).toBeVisible();

  // The page's own button creates a task in To do, and the new task opens in its side sheet.
  await page.getByRole('button', { name: 'Nueva tarea', exact: true }).click();
  const creating = page.getByRole('dialog', { name: 'Nueva tarea', exact: true });
  await creating.getByLabel('Título', { exact: true }).fill(firstTitle);
  await creating.getByRole('button', { name: 'Crear tarea', exact: true }).click();
  await expect(page.getByRole('dialog', { name: `Tarea ${first}`, exact: true })).toBeVisible();
  await expect(page).toHaveURL(new RegExp(`task=${first}`));
  await page.keyboard.press('Escape');
  await expect(page).not.toHaveURL(/task=/);
  await expect(column(page, 'todo').getByText(firstTitle, { exact: true })).toBeVisible();

  // A column's own quick add creates a task in the status of that column.
  const backlog = column(page, 'backlog');
  await backlog.getByRole('button', { name: 'Añadir tarea', exact: true }).click();
  await backlog.getByRole('textbox', { name: 'Título de la tarea', exact: true }).fill(secondTitle);
  await backlog.getByRole('button', { name: 'Crear', exact: true }).click();
  await expect(backlog.getByText(secondTitle, { exact: true })).toBeVisible();

  // The pointer moves the first task to In progress, and then on to In review.
  await dragCardTo(page, first, 'in_progress');
  await expect(page.getByText(`Tarea ${first} movida a En curso.`, { exact: true })).toBeVisible();
  await expect(column(page, 'in_progress').getByText(firstTitle, { exact: true })).toBeVisible();

  await dragCardTo(page, first, 'in_review');
  await expect(
    page.getByText(`Tarea ${first} movida a En revisión.`, { exact: true }),
  ).toBeVisible();
  await expect(column(page, 'in_review').getByText(firstTitle, { exact: true })).toBeVisible();
  await expect(card(column(page, 'in_progress'), first)).toHaveCount(0);

  // The project's header counts its open tasks: the task in Backlog and the one in review.
  await expect(
    page.getByText(`${key} · Interno · 2 tareas abiertas`, { exact: true }),
  ).toBeVisible();
  // The title is on the board once: the card's drop animation, which draws a copy of it, has ended.
  await expect(page.getByText(firstTitle, { exact: true })).toHaveCount(1);
  await column(page, 'backlog').scrollIntoViewIfNeeded();
  await capture(page, '21-project-board');

  // The server holds the new status, and the second task stayed in Backlog.
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const moved = await request.get(`/api/v1/tasks/${first}`, { headers: bearer(token) });
  expect(moved.status()).toBe(200);
  expect(((await moved.json()) as { status: string }).status).toBe('in_review');
  const listed = await request.get(`/api/v1/tasks?project=${key}`, { headers: bearer(token) });
  const items = ((await listed.json()) as { items: { title: string; status: string }[] }).items;
  expect(items.find((task) => task.title === secondTitle)?.status).toBe('backlog');
});
