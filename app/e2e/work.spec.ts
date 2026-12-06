import type { Locator, Page } from '@playwright/test';
import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { capture, mainNavigation, signIn } from './support/ui';

// The work screens of milestone M2-D: projects, the board, the side sheet of a task, the task page, My tasks and the
// activity feed (docs/milestones/M2-work-and-mcp.md, App). Each flow runs through the screens; the API only reads back
// what a flow changed.

/** A column of the board, by its status (the `data-status` of the column). */
const column = (page: Page, status: string) => page.locator(`section[data-status="${status}"]`);

/**
 * True when the element's own font is proportional: a monospace face gives every character the same width, so
 * the width of a row of narrow letters is close to that of a row of wide ones.
 */
async function usesProportionalFont(locator: Locator): Promise<boolean> {
  return locator.evaluate((element) => {
    const context = document.createElement('canvas').getContext('2d');
    if (!context) {
      throw new Error('no canvas context');
    }
    const style = getComputedStyle(element);
    context.font = `${style.fontSize} ${style.fontFamily}`;
    const narrow = context.measureText('iiiiiiiiiiiiiiiiiiiiiiii').width;
    const wide = context.measureText('WWWWWWWWWWWWWWWWWWWWWWWW').width;
    return narrow < wide * 0.8;
  });
}

/** A card of the board by its key, for example `WEB-3`. */
const card = (page: Page, key: string) =>
  page.getByRole('button', { name: new RegExp(`^${key}\\b`) });

/** A random project key: uppercase letters only, six of them (the server's rule is 2 to 10). */
function randomProjectKey(): string {
  return Array.from({ length: 6 }, () =>
    String.fromCharCode(65 + Math.floor(Math.random() * 26)),
  ).join('');
}

test('the staff creates a project, reads the projects and the board, and moves a task with the keyboard', async ({
  page,
  request,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());

  // Projects: the list shows the seeded projects; a new one opens on its own page.
  await mainNavigation(page).getByRole('link', { name: 'Proyectos', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Proyectos', exact: true, level: 1 }),
  ).toBeVisible();
  await expect(page.getByRole('link', { name: 'Acme website', exact: true })).toBeVisible();
  await capture(page, '15-projects');

  const key = randomProjectKey();
  const projectName = `Proyecto ${uniqueSuffix()}`;
  await page.getByRole('button', { name: 'Nuevo proyecto', exact: true }).click();
  await page.getByRole('dialog').getByLabel('Clave', { exact: true }).fill(key);
  await page.getByRole('dialog').getByLabel('Nombre', { exact: true }).fill(projectName);
  await page.getByRole('dialog').getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`/projects/view/\\?key=${key}$`));
  await expect(
    page.getByRole('heading', { name: projectName, exact: true, level: 1 }),
  ).toBeVisible();

  // The seeded project: the board has one column per status, and WEB-3 starts in To do.
  await page.goto('/projects/view/?key=WEB');
  await expect(
    page.getByRole('heading', { name: 'Acme website', exact: true, level: 1 }),
  ).toBeVisible();
  for (const status of ['backlog', 'todo', 'in_progress', 'in_review', 'done', 'canceled']) {
    await expect(column(page, status)).toBeVisible();
  }
  await expect(column(page, 'todo').getByText('Write the onboarding copy')).toBeVisible();
  await capture(page, '31-project-board');

  // Keyboard move: Space picks the card up, the right arrow moves it to the next column, Space drops it.
  const moved = card(page, 'WEB-3');
  await moved.focus();
  await page.keyboard.press('Space');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Space');
  await expect(column(page, 'in_progress').getByText('WEB-3')).toBeVisible();
  // The confirmation is body text as well: it uses the interface font, not a monospace face.
  const confirmation = page.getByText('Tarea WEB-3 movida a En curso.', { exact: true });
  await expect(confirmation).toBeVisible();
  expect(await usesProportionalFont(confirmation)).toBe(true);
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const after = await request.get('/api/v1/tasks/WEB-3', { headers: bearer(token) });
  expect(((await after.json()) as { status: string }).status).toBe('in_progress');

  // The side sheet of a task: its status changes from the select, without dragging.
  await card(page, 'WEB-4').click();
  const sheet = page.getByRole('dialog', { name: 'Tarea WEB-4', exact: true });
  await expect(sheet).toBeVisible();
  await expect(page).toHaveURL(/task=WEB-4/);
  await sheet.getByLabel('Estado', { exact: true }).click();
  await page.getByRole('option', { name: 'En revisión', exact: true }).click();
  await expect(sheet.getByLabel('Estado', { exact: true })).toHaveText('En revisión');
  await capture(page, '32-task-sheet');
  await page.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  await expect(page).not.toHaveURL(/task=/);
  await expect(column(page, 'in_review').getByText('WEB-4')).toBeVisible();
});

test('a description shows a script tag as text, and the task page logs time', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const suffix = uniqueSuffix();
  const title = `Markdown ${suffix}`;
  const created = await request.post('/api/v1/tasks', {
    headers: bearer(token),
    data: {
      project: 'WEB',
      title,
      description: '<script>window.__qdXss = true;</script>\n\n**negrita** segura',
    },
  });
  expect(created.status()).toBe(201);
  const task = (await created.json()) as { key: string };
  // A comment with a script tag of its own (the comments are Markdown too).
  const commented = await request.post(`/api/v1/tasks/${task.key}/comments`, {
    headers: bearer(token),
    data: { body: '<script>window.__qdCommentXss = true;</script> comentario segura' },
  });
  expect(commented.status()).toBe(201);

  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto(`/tasks/view/?key=${task.key}`);
  // The title is an editable field, not a heading.
  await expect(page.locator('#task-title')).toHaveValue(title);

  // Raw HTML is off: the tag is text, no script element is created and no script runs.
  const description = page.locator('section[aria-labelledby="task-description-title"]');
  await expect(description).toContainText('<script>window.__qdXss = true;</script>');
  await expect(description.locator('script')).toHaveCount(0);
  await expect(description.locator('strong', { hasText: 'negrita' })).toBeVisible();
  expect(
    await page.evaluate(() => (window as unknown as { __qdXss?: boolean }).__qdXss),
  ).toBeUndefined();

  // The comment with a script tag is text in the comments list too, and no script runs.
  const comments = page.locator('section', {
    has: page.getByRole('heading', { name: 'Comentarios', exact: true }),
  });
  await expect(comments.getByText('<script>window.__qdCommentXss = true;</script>')).toBeVisible();
  await expect(comments.locator('script')).toHaveCount(0);
  expect(
    await page.evaluate(() => (window as unknown as { __qdCommentXss?: boolean }).__qdCommentXss),
  ).toBeUndefined();

  // Time: a manual entry of 45 minutes appears in the task's time table with the duration.
  await page.getByRole('button', { name: 'Registrar tiempo', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: `Registrar tiempo en ${task.key}`, exact: true });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel('Minutos', { exact: true }).fill('45');
  await dialog.getByRole('button', { name: 'Registrar tiempo', exact: true }).click();
  await expect(page.getByText('Tiempo registrado.', { exact: true })).toBeVisible();
  await expect(page.getByRole('table').getByText('45 min', { exact: true })).toBeVisible();
  await capture(page, '33-task-page');
});

test('My tasks groups the open tasks, and the activity feed shows the changes', async ({
  page,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());

  // The administrator's open task WEB-5 is in review: the group of that status lists it.
  await mainNavigation(page).getByRole('link', { name: 'Mis tareas', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Mis tareas', exact: true, level: 1 }),
  ).toBeVisible();
  await expect(page.getByRole('heading', { name: /En revisión/ })).toBeVisible();
  await expect(page.getByRole('link', { name: 'WEB-5', exact: true })).toBeVisible();
  await capture(page, '19-my-tasks');

  // The activity feed: the logged time of the previous flow is one of its rows.
  await mainNavigation(page).getByRole('link', { name: 'Actividad', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Actividad', exact: true, level: 1 }),
  ).toBeVisible();
  // The action cell also names the minutes: `Tiempo registrado · 45 min`.
  await expect(page.getByRole('cell', { name: /Tiempo registrado/ }).first()).toBeVisible();
  await capture(page, '20-activity');
});
