import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { apiCreateTask } from './support/work';
import { signIn } from './support/ui';

// The comments of a task with more of them than its detail carries (docs/milestones/M2-work-and-mcp.md, M2 security review):
// the page shows the newest fifty, oldest first, and says how many the task has in all.

test('a task with more than fifty comments shows its newest ones and says how many there are', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const title = `Muchos comentarios ${suffix}`;
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const task = await apiCreateTask(request, token, { project: 'WEB', title });
  for (let index = 1; index <= 51; index += 1) {
    const posted = await request.post(`/api/v1/tasks/${task.key}/comments`, {
      data: { body: `Comentario ${index} ${suffix}` },
      headers: bearer(token),
    });
    expect(posted.status(), `comment ${index}`).toBe(201);
  }

  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto(`/tasks/view/?key=${task.key}`);
  await expect(page.locator('#task-title')).toHaveValue(title);
  await expect(
    page.getByText('Se muestran los 50 comentarios más recientes de 51.', { exact: true }),
  ).toBeVisible();
  await expect(page.getByText(`Comentario 51 ${suffix}`, { exact: true })).toBeVisible();
  await expect(page.getByText(`Comentario 1 ${suffix}`, { exact: true })).toHaveCount(0);
});

test('a task with more comments than its detail carries shows the earlier ones on request', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const title = `Comentarios anteriores ${suffix}`;
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const task = await apiCreateTask(request, token, { project: 'WEB', title });
  for (let index = 1; index <= 55; index += 1) {
    const posted = await request.post(`/api/v1/tasks/${task.key}/comments`, {
      data: { body: `Comentario ${index} ${suffix}` },
      headers: bearer(token),
    });
    expect(posted.status(), `comment ${index}`).toBe(201);
  }

  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto(`/tasks/view/?key=${task.key}`);
  await expect(page.locator('#task-title')).toHaveValue(title);
  await expect(page.getByText(`Comentario 55 ${suffix}`, { exact: true })).toBeVisible();
  await expect(page.getByText(`Comentario 1 ${suffix}`, { exact: true })).toHaveCount(0);

  const show = page.getByRole('button', { name: 'Mostrar comentarios anteriores', exact: true });
  await show.click();
  await expect(page.getByText(`Comentario 1 ${suffix}`, { exact: true })).toBeVisible();
  await expect(show).toHaveCount(0);
});
