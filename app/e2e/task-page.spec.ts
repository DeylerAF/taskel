import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiCreateToken, apiSignIn } from './support/api';
import { baseUrl, seedPassword, uniqueSuffix } from './support/config';
import { callTool } from './support/mcp';
import { capture, mainNavigation, signIn } from './support/ui';

// The task page and the activity feed of milestone M2 (docs/milestones/M2-work-and-mcp.md, Tests and App): a task shows its
// comments and its activity, and a change made through Claude carries the "via Claude" mark with the client's name.

/** The User-Agent of the client that calls the endpoint; the endpoint logs it as the client label of the calls. */
const CLAUDE_AGENT = 'taskel-e2e-claude/1.0';

test('the task page shows its comments and activity, and a comment sent through Claude is marked', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto('/tasks/view/?key=WEB-2');
  await expect(page.locator('#task-title')).toHaveValue('Fix the contact form validation');

  const comments = page.locator('section', {
    has: page.getByRole('heading', { name: 'Comentarios', exact: true }),
  });
  const activity = page.locator('section', {
    has: page.getByRole('heading', { name: 'Actividad', exact: true }),
  });

  // The seeded comment and the seeded rows of the task are there.
  await expect(comments.getByText('Taskel Member', { exact: true })).toBeVisible();
  await expect(
    comments.getByText('Reproduced in Safari: the message disappears after the second try.'),
  ).toBeVisible();
  await expect(activity.getByText('Tarea creada', { exact: true })).toBeVisible();
  const commentRows = activity.getByText('Comentario en la tarea', { exact: true });
  await expect(commentRows.first()).toBeVisible();
  const before = await commentRows.count();

  // A comment written on the page: Markdown shows as Markdown, and the activity gains one row.
  const body = `Revisado en el navegador ${suffix} con **negrita**`;
  await page.getByLabel('Nuevo comentario', { exact: true }).fill(body);
  await page.getByRole('button', { name: 'Comentar', exact: true }).click();
  await expect(comments.getByText(`Revisado en el navegador ${suffix}`)).toBeVisible();
  await expect(comments.locator('strong', { hasText: 'negrita' })).toBeVisible();
  await expect(commentRows).toHaveCount(before + 1);

  // A comment sent through Claude: the same member's personal token, the MCP endpoint, the client's name.
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  const claudeToken = await apiCreateToken(request, adminToken, `Claude ${suffix}`, 1);
  const claudeBody = `Comentario enviado desde Claude ${suffix}`;
  const answer = await callTool(
    request,
    `${baseUrl()}/mcp`,
    claudeToken,
    'add_task_comment',
    { key: 'WEB-2', body: claudeBody },
    CLAUDE_AGENT,
  );
  expect(answer.isError ?? false, 'the comment was accepted').toBe(false);

  // After a reload the comment is listed, and its activity row carries the "via Claude" mark and the client's name.
  await page.reload();
  await expect(comments.getByText(claudeBody)).toBeVisible();
  const claudeRow = activity
    .getByRole('row')
    .filter({ hasText: CLAUDE_AGENT })
    .filter({ hasText: 'Comentario en la tarea' });
  await expect(claudeRow).toHaveCount(1);
  await expect(claudeRow.getByText('vía Claude', { exact: true })).toBeVisible();
  await capture(page, '24-task-page');

  // The activity feed filters the rows of Claude's channel, and the comment is among them.
  await mainNavigation(page).getByRole('link', { name: 'Actividad', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Actividad', exact: true, level: 1 }),
  ).toBeVisible();
  await page.locator('#activity-channel').click();
  await page.getByRole('option', { name: 'vía Claude', exact: true }).click();
  const feed = page.getByRole('row').filter({ hasText: CLAUDE_AGENT });
  await expect(feed.first()).toContainText('vía Claude');
  await expect(feed.first()).toContainText('Comentario en la tarea');
  await expect(feed.first()).toContainText('WEB-2');
  await capture(page, '25-activity-claude');
});
