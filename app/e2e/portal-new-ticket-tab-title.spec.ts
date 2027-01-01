import type { APIRequestContext, Page } from '@playwright/test';
import type { ClientDto } from '../src/types/api';
import { SEED } from './support/accounts';
import { apiAcceptInvite, apiCreateUser, apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { expect, test } from './support/test';
import { mainNavigation, signIn } from './support/ui';

// The tab title of the portal new ticket page (docs/SPEC.md, section 4, "Tab title", TK-1032). The page names itself
// with `portal.newTicket` in the language of the interface and puts `Taskel` back when the user leaves it. Each test
// signs in as a client user of a client organisation of its own, so switching the language never touches the seeded
// accounts and the tickets a test creates never change what the seeded clients see.

const APP = 'Taskel';
const NEW_ES = 'Nuevo ticket';
const NEW_EN = 'New ticket';

/** A fresh client user of a fresh client organisation, signed in to the portal. The language is Spanish, the default. */
async function freshClient(page: Page, request: APIRequestContext): Promise<void> {
  const suffix = uniqueSuffix();
  const email = `newtab.${suffix}@newtab.test`;
  const password = `newtab-${suffix}-password`;
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  const organisation = await request.post('/api/v1/clients', {
    data: { name: `Pestaña ${suffix}` },
    headers: bearer(adminToken),
  });
  expect(organisation.status()).toBe(201);
  const client = (await organisation.json()) as ClientDto;
  const created = await apiCreateUser(request, adminToken, {
    email,
    name: `Pestaña ${suffix}`,
    kind: 'client',
    role: 'client_user',
    client_id: client.id,
  });
  await apiAcceptInvite(request, created.invite_url, password);
  await signIn(page, email, password);
}

async function switchLanguage(page: Page, from: 'es' | 'en'): Promise<void> {
  const menu = from === 'es' ? 'Cuenta y preferencias' : 'Account and preferences';
  const language = from === 'es' ? 'English' : 'Español';
  await page.getByRole('button', { name: menu, exact: true }).click();
  await page.getByRole('menuitemradio', { name: language, exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('lang', from === 'es' ? 'en' : 'es');
}

async function openNewTicket(page: Page): Promise<void> {
  await page.goto('/portal/tickets/new/');
  await expect(page).toHaveURL(/\/portal\/tickets\/new\/$/);
}

test('the new ticket page names itself in Spanish by default', async ({ page, request }) => {
  await freshClient(page, request);
  await openNewTicket(page);
  await expect(page.getByRole('heading', { name: NEW_ES, exact: true })).toBeVisible();
  await expect(page).toHaveTitle(NEW_ES);
});

test('the new ticket page names itself in English when the interface is English', async ({
  page,
  request,
}) => {
  await freshClient(page, request);
  await switchLanguage(page, 'es');
  await openNewTicket(page);
  await expect(page.getByRole('heading', { name: NEW_EN, exact: true })).toBeVisible();
  await expect(page).toHaveTitle(NEW_EN);
});

test('the tab follows the list, the navigation, the back button and the language', async ({
  page,
  request,
}) => {
  await freshClient(page, request);

  // From the list to the form, and back through the portal navigation.
  await page.goto('/portal/tickets/');
  await expect(page.getByRole('heading').first()).toBeVisible();
  await expect(page).toHaveTitle(APP);
  await page.getByRole('link', { name: NEW_ES, exact: true }).click();
  await expect(page).toHaveURL(/\/portal\/tickets\/new\/$/);
  await expect(page).toHaveTitle(NEW_ES);
  await mainNavigation(page)
    .getByRole('link', { name: /^Tickets/ })
    .click();
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);
  await expect(page).toHaveTitle(APP);

  // The back button.
  await page.getByRole('link', { name: NEW_ES, exact: true }).click();
  await expect(page).toHaveTitle(NEW_ES);
  await page.goBack();
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);
  await expect(page).toHaveTitle(APP);

  // The portal home.
  await page.getByRole('link', { name: NEW_ES, exact: true }).click();
  await expect(page).toHaveTitle(NEW_ES);
  await mainNavigation(page).getByRole('link').first().click();
  await expect(page).toHaveURL(/\/portal\/$/);
  await expect(page).toHaveTitle(APP);

  // A language switch on the page changes the title, in both directions.
  await openNewTicket(page);
  await expect(page).toHaveTitle(NEW_ES);
  await switchLanguage(page, 'es');
  await expect(page).toHaveTitle(NEW_EN);
  await expect(page).toHaveURL(/\/portal\/tickets\/new\/$/);
  await switchLanguage(page, 'en');
  await expect(page).toHaveTitle(NEW_ES);

  // The list link follows the language too.
  await switchLanguage(page, 'es');
  await page.goto('/portal/tickets/');
  await page.getByRole('link', { name: NEW_EN, exact: true }).click();
  await expect(page).toHaveURL(/\/portal\/tickets\/new\/$/);
  await expect(page).toHaveTitle(NEW_EN);
});

test('a reload of the new ticket page keeps the title', async ({ page, request }) => {
  await freshClient(page, request);
  await openNewTicket(page);
  await expect(page).toHaveTitle(NEW_ES);
  await page.reload();
  await expect(page.getByRole('heading', { name: NEW_ES, exact: true })).toBeVisible();
  await expect(page).toHaveTitle(NEW_ES);
});

test('the home and the list keep Taskel when opened directly', async ({ page, request }) => {
  await freshClient(page, request);
  for (const path of ['/portal/', '/portal/tickets/']) {
    await page.goto(path);
    await expect(page).toHaveURL(new RegExp(`${path}$`));
    await expect(page.getByRole('heading').first()).toBeVisible();
    await expect(page).toHaveTitle(APP);
  }
});

test('after a ticket is created the tab names the ticket, never the form', async ({
  page,
  request,
}) => {
  await freshClient(page, request);
  await openNewTicket(page);
  await expect(page).toHaveTitle(NEW_ES);
  const title = `Pestaña del formulario ${uniqueSuffix()}`;
  await page.getByLabel('Título').fill(title);
  await page.getByLabel('Descripción').fill('The tab must name the new ticket once it is created.');
  // Watch the whole head: Next may replace the <title> element itself, which would leave an observer on it blind.
  await page.evaluate(() => {
    const seen: string[] = [];
    (window as unknown as { __titles: string[] }).__titles = seen;
    new MutationObserver(() => seen.push(document.title)).observe(document.head, {
      childList: true,
      characterData: true,
      subtree: true,
    });
  });
  await page.getByRole('button', { name: 'Enviar ticket', exact: true }).click();
  await expect(page).toHaveURL(/\/portal\/tickets\/view\/\?id=TK-\d+$/);
  const ticketTitle = new RegExp(`^TK-\\d+ · ${title}$`);
  await expect(page).toHaveTitle(ticketTitle);
  // Once the ticket title is shown, the form title never comes back.
  const seen = await page.evaluate(() => (window as unknown as { __titles: string[] }).__titles);
  const arrived = seen.findIndex((shown) => ticketTitle.test(shown));
  expect(arrived).toBeGreaterThanOrEqual(0);
  expect(seen.slice(arrived).filter((shown) => shown === NEW_ES || shown === NEW_EN)).toEqual([]);
});
