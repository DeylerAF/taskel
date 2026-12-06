import { SEED } from './support/accounts';
import { apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { acmeBug } from './support/tickets';
import { expect, test } from './support/test';
import { signIn } from './support/ui';

// The layout of the staff inbox and of the drafts of a thread (docs/milestones/M4-dashboard.md, Carried over from M3, item 12).

test('the inbox filters fit one row at 1280 px', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto('/tickets/');
  const ids = [
    'inbox-search',
    'inbox-client',
    'inbox-project',
    'inbox-kind',
    'inbox-priority',
    'inbox-unread',
  ];
  for (const id of ids) {
    await expect(page.locator(`#${id}`)).toBeVisible();
  }
  const boxes = [];
  for (const id of ids) {
    const box = await page.locator(`#${id}`).boundingBox();
    if (!box) {
      throw new Error(`the filter ${id} is not on the screen`);
    }
    boxes.push(box);
  }

  // One row: the lowest top is above the highest bottom, so every control shares one band of the page.
  expect(Math.max(...boxes.map((box) => box.y))).toBeLessThan(
    Math.min(...boxes.map((box) => box.y + box.height)),
  );
  // The row stays inside the page: no control is cut off and the page does not scroll sideways.
  const width = await page.evaluate(() => document.documentElement.clientWidth);
  for (const box of boxes) {
    expect(box.x + box.width).toBeLessThanOrEqual(width);
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
    width,
  );
});

test('the drafts block of a thread has clear space below its last message', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const ticket = await acmeBug(request, `Drafts below the thread ${suffix}`);
  const member = await apiSignIn(request, SEED.member.email, seedPassword());
  const reply = await request.post(`/api/v1/tickets/${ticket.key}/messages`, {
    data: { body: `The team answered ${suffix}.`, visibility: 'public' },
    headers: bearer(member),
  });
  expect(reply.status()).toBe(201);
  const draft = await request.post(`/api/v1/tickets/${ticket.key}/messages`, {
    data: { body: `A reply that is still a draft ${suffix}.`, visibility: 'public', draft: true },
    headers: bearer(member),
  });
  expect(draft.status()).toBe(201);

  await signIn(page, SEED.member.email, seedPassword());
  await page.goto(`/tickets/view/?id=${ticket.key}`);
  await expect(page.getByRole('heading', { name: 'Borradores (1)', exact: true })).toBeVisible();
  const last = page.locator('li[data-message-kind]:not([data-message-kind="draft"])').last();
  await expect(last).toContainText(`The team answered ${suffix}.`);
  const lastBox = await last.boundingBox();
  const draftsBox = await page.locator('#ticket-drafts-title').boundingBox();
  if (!lastBox || !draftsBox) {
    throw new Error('the last message or the drafts are not on the screen');
  }
  expect(draftsBox.y - (lastBox.y + lastBox.height)).toBeGreaterThanOrEqual(24);
});
