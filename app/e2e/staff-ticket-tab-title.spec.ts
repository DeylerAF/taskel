import type { APIRequestContext } from '@playwright/test';
import { apiSignIn, bearer } from './support/api';
import { SEED } from './support/accounts';
import { seedPassword, uniqueSuffix } from './support/config';
import { acmeBug } from './support/tickets';
import { expect, test } from './support/test';
import { mainNavigation, signIn } from './support/ui';

// The tab title of the staff ticket view (docs/SPEC.md, section 4, "Tab title", TK-1026).

const APP = 'Taskel';
const TK_1001 = 'TK-1001 · The contact form goes blank';

async function serverTitle(request: APIRequestContext, key: string): Promise<string> {
  const token = await apiSignIn(request, SEED.member.email, seedPassword());
  const response = await request.get(`/api/v1/tickets/${key}`, { headers: bearer(token) });
  expect(response.status(), `read ${key}`).toBe(200);
  return ((await response.json()) as { title: string }).title;
}

test('the tab names the open ticket once it has loaded', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto('/tickets/view/?id=TK-1001');
  await expect(
    page.getByRole('heading', { level: 1, name: 'The contact form goes blank' }),
  ).toBeVisible();
  await expect(page).toHaveTitle(TK_1001);
});

test('the tab keeps Taskel while the ticket loads and then follows the answer', async ({
  page,
}) => {
  await signIn(page, SEED.member.email, seedPassword());
  let release: () => void = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route('**/api/v1/tickets/TK-1001', async (route) => {
    if (route.request().method() === 'GET') {
      await held;
    }
    await route.continue();
  });
  await page.goto('/tickets/view/?id=TK-1001');
  await page.waitForTimeout(500);
  await expect(page).toHaveTitle(APP);
  release();
  await expect(page).toHaveTitle(TK_1001);
});

test('the tab goes back to Taskel with the back-to-inbox link', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto('/tickets/view/?id=TK-1001');
  await expect(page).toHaveTitle(TK_1001);
  await page.getByRole('link', { name: 'Volver a los tickets' }).click();
  await expect(page).toHaveURL(/\/tickets\/$/);
  await expect(page).toHaveTitle(APP);
});

test('the tab goes back to Taskel with the browser back button', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto('/tickets/');
  await page.getByRole('tab', { name: 'Todos', exact: true }).click();
  await page
    .getByRole('table')
    .getByRole('link', { name: /TK-1001/ })
    .first()
    .click();
  await expect(page).toHaveTitle(TK_1001);
  await page.goBack();
  await expect(page).toHaveURL(/\/tickets\/$/);
  await expect(page).toHaveTitle(APP);
});

test('the tab goes back to Taskel when moving to another page through the sidebar', async ({
  page,
}) => {
  await signIn(page, SEED.member.email, seedPassword());
  for (const target of ['/tickets', '/dashboard']) {
    await page.goto('/tickets/view/?id=TK-1001');
    await expect(page).toHaveTitle(TK_1001);
    await mainNavigation(page).locator(`a[href^="${target}"]`).first().click();
    await expect(page).toHaveURL(new RegExp(`${target}/?$`));
    await expect(page).toHaveTitle(APP);
  }
});

test('a ticket that cannot be shown leaves the title at Taskel', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  for (const id of ['TK-999999', 'hello']) {
    await page.goto(`/tickets/view/?id=${id}`);
    await expect(
      page.getByRole('alert').filter({ hasText: 'No hay ningún ticket con ese número.' }),
      id,
    ).toBeVisible();
    await expect(page, id).toHaveTitle(APP);
  }
});

test('the tab follows a title changed in the edit dialog', async ({ page, request }) => {
  const suffix = uniqueSuffix();
  const ticket = await acmeBug(request, `Old title ${suffix}`);
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto(`/tickets/view/?id=${ticket.key}`);
  await expect(page).toHaveTitle(`${ticket.key} · Old title ${suffix}`);
  await page.getByRole('button', { name: 'Editar ticket', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Editar ticket', exact: true });
  await dialog.getByLabel('Título', { exact: true }).fill(`New title ${suffix}`);
  await dialog.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(page.getByText('Ticket guardado.', { exact: true })).toBeVisible();
  await expect(page).toHaveTitle(`${ticket.key} · New title ${suffix}`);
});

test('moving to another ticket never shows the title of the first one', async ({
  page,
  request,
}) => {
  const second = await serverTitle(request, 'TK-1002');
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto('/tickets/view/?id=TK-1001');
  await expect(page).toHaveTitle(TK_1001);
  await page.evaluate(() => {
    const seen: string[] = [];
    (window as unknown as { __titles: string[] }).__titles = seen;
    new MutationObserver(() => seen.push(document.title)).observe(document.head, {
      childList: true,
      characterData: true,
      subtree: true,
    });
  });
  await page.getByRole('link', { name: 'Volver a los tickets' }).click();
  await expect(page).toHaveURL(/\/tickets\/$/);
  await page.getByRole('tab', { name: 'Todos', exact: true }).click();
  await page
    .getByRole('table')
    .getByRole('link', { name: /TK-1002/ })
    .first()
    .click();
  await expect(page).toHaveTitle(`TK-1002 · ${second}`);
  const seen = await page.evaluate(() => (window as unknown as { __titles: string[] }).__titles);
  const arrived = seen.indexOf(`TK-1002 · ${second}`);
  expect(arrived).toBeGreaterThanOrEqual(0);
  expect(seen.slice(arrived).filter((title) => title.startsWith('TK-1001'))).toEqual([]);
});

test('the other staff pages keep Taskel', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  for (const path of ['/tickets/', '/dashboard/']) {
    await page.goto(path);
    await expect(page.getByRole('heading').first()).toBeVisible();
    await expect(page).toHaveTitle(APP);
  }
});

test('the portal ticket view still names the ticket', async ({ page }) => {
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  await page.goto('/portal/tickets/view/?id=TK-1001');
  await expect(page).toHaveTitle(TK_1001);
});
