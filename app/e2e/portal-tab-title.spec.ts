import type { APIRequestContext } from '@playwright/test';
import { apiSignIn, bearer } from './support/api';
import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { expect, test } from './support/test';
import { mainNavigation, signIn } from './support/ui';

// The tab title of the client portal (docs/SPEC.md, section 4, "Tab title", TK-1031). The ticket view names the open
// ticket in the tab; every other page keeps `Taskel`. The seed gives Acme's client accounts the tickets TK-1001 to TK-1004.
// The tests sign in as Acme's admin, so the read marks of Acme's user, which portal.spec.ts counts on, stay untouched.

const APP = 'Taskel';
const TK_1001 = 'TK-1001 · The contact form goes blank';

/** The title of a ticket as the server has it, read as a staff member. */
async function serverTitle(request: APIRequestContext, key: string): Promise<string> {
  const token = await apiSignIn(request, SEED.member.email, seedPassword());
  const response = await request.get(`/api/v1/tickets/${key}`, { headers: bearer(token) });
  expect(response.status(), `read ${key}`).toBe(200);
  return ((await response.json()) as { title: string }).title;
}

test('the tab names the open ticket once it has loaded', async ({ page }) => {
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  await page.goto('/portal/tickets/view/?id=TK-1001');
  await expect(page).toHaveTitle(TK_1001);
});

test('the tab keeps Taskel while the ticket loads and then follows the answer', async ({
  page,
}) => {
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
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
  await page.goto('/portal/tickets/view/?id=TK-1001');
  await page.waitForTimeout(500);
  await expect(page).toHaveTitle(APP);
  release();
  await expect(page).toHaveTitle(TK_1001);
});

test('the tab goes back to Taskel on the list, on the home and with the back button', async ({
  page,
}) => {
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  await mainNavigation(page)
    .getByRole('link', { name: /^Tickets/ })
    .click();
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);
  await expect(page).toHaveTitle(APP);
  await page
    .getByRole('table')
    .getByRole('link', { name: /TK-1001/ })
    .first()
    .click();
  await expect(page).toHaveTitle(TK_1001);

  // The back button.
  await page.goBack();
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);
  await expect(page).toHaveTitle(APP);

  // The portal navigation to the list.
  await page
    .getByRole('table')
    .getByRole('link', { name: /TK-1001/ })
    .first()
    .click();
  await expect(page).toHaveTitle(TK_1001);
  await mainNavigation(page)
    .getByRole('link', { name: /^Tickets/ })
    .click();
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);
  await expect(page).toHaveTitle(APP);

  // The portal navigation to the home.
  await page
    .getByRole('table')
    .getByRole('link', { name: /TK-1001/ })
    .first()
    .click();
  await expect(page).toHaveTitle(TK_1001);
  await mainNavigation(page).getByRole('link').first().click();
  await expect(page).toHaveURL(/\/portal\/$/);
  await expect(page).toHaveTitle(APP);
});

test('the other portal pages keep Taskel', async ({ page }) => {
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  for (const path of ['/portal/', '/portal/tickets/', '/portal/tickets/new/']) {
    await page.goto(path);
    await expect(page).toHaveURL(new RegExp(`${path}$`));
    await expect(page.getByRole('heading').first()).toBeVisible();
    await expect(page).toHaveTitle(APP);
  }
});

test('a ticket that cannot be shown leaves the title at Taskel', async ({ page }) => {
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  for (const id of ['TK-1005', 'TK-999999', 'hello']) {
    await page.goto(`/portal/tickets/view/?id=${id}`);
    await expect(
      page.getByRole('alert').filter({ hasText: 'No hay ningún ticket con ese número.' }),
      id,
    ).toBeVisible();
    await expect(page, id).toHaveTitle(APP);
  }
});

test('the tab follows a title that staff change while the page is open', async ({
  page,
  request,
}) => {
  const original = await serverTitle(request, 'TK-1001');
  const staff = await apiSignIn(request, SEED.member.email, seedPassword());
  const renamed = `${original} (renamed)`;
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  await page.goto('/portal/tickets/view/?id=TK-1001');
  await expect(page).toHaveTitle(`TK-1001 · ${original}`);
  try {
    const patched = await request.patch('/api/v1/tickets/TK-1001', {
      headers: bearer(staff),
      data: { title: renamed },
    });
    expect(patched.status()).toBe(200);
    await page.reload();
    await expect(page).toHaveTitle(`TK-1001 · ${renamed}`);
  } finally {
    await request.patch('/api/v1/tickets/TK-1001', {
      headers: bearer(staff),
      data: { title: original },
    });
  }
});

test('moving to another ticket never shows the title of the first one', async ({
  page,
  request,
}) => {
  const second = await serverTitle(request, 'TK-1002');
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  await page.goto('/portal/tickets/view/?id=TK-1001');
  await expect(page).toHaveTitle(TK_1001);
  await page.evaluate(() => {
    const seen: string[] = [];
    (window as unknown as { __titles: string[] }).__titles = seen;
    // Watch the whole head: Next may replace the <title> element itself, which would leave an observer on it blind.
    new MutationObserver(() => seen.push(document.title)).observe(document.head, {
      childList: true,
      characterData: true,
      subtree: true,
    });
  });
  await mainNavigation(page)
    .getByRole('link', { name: /^Tickets/ })
    .click();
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

test('the staff ticket view keeps Taskel', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto('/tickets/view/?id=TK-1001');
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page).toHaveTitle(APP);
});
