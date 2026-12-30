import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { expect, test } from './support/test';
import { mainNavigation, signIn } from './support/ui';

// TK-1030: the filters of the portal's ticket list live in its address, so opening a ticket and pressing Back keeps them.
// The seed: Acme's user sees TK-1001 to TK-1004; TK-1003 waits for the client.

test('a filter replaces the history entry and survives opening a ticket and Back', async ({
  page,
}) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await mainNavigation(page)
    .getByRole('link', { name: /^Tickets/ })
    .click();
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);
  const table = page.getByRole('table');
  await expect(table.getByRole('row')).toHaveCount(5);

  const before = await page.evaluate(() => history.length);
  await page.getByRole('combobox', { name: 'Estado' }).click();
  await page.getByRole('option', { name: 'Esperando tu respuesta', exact: true }).click();
  await expect(page).toHaveURL(/\/portal\/tickets\/\?status=waiting$/);
  await expect(table.getByRole('row')).toHaveCount(2);
  expect(await page.evaluate(() => history.length)).toBe(before);

  await table
    .getByRole('link', { name: /TK-1003/ })
    .first()
    .click();
  await expect(page).not.toHaveURL(/\/portal\/tickets\/\?/);
  await page.goBack();

  await expect(page).toHaveURL(/\/portal\/tickets\/\?status=waiting$/);
  await expect(page.getByRole('combobox', { name: 'Estado' })).toContainText(
    'Esperando tu respuesta',
  );
  await expect(table.getByRole('row')).toHaveCount(2);
  await expect(table).toContainText('TK-1003');
});

test('one Back from a ticket lands on the filtered list, not before it', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await mainNavigation(page)
    .getByRole('link', { name: /^Tickets/ })
    .click();
  await page.getByRole('combobox', { name: 'Estado' }).click();
  await page.getByRole('option', { name: 'Esperando tu respuesta', exact: true }).click();
  await expect(page).toHaveURL(/\?status=waiting$/);
  await page
    .getByRole('table')
    .getByRole('link', { name: /TK-1003/ })
    .first()
    .click();
  await expect(page).not.toHaveURL(/\/portal\/tickets\/\?/);
  await page.goBack();
  await expect(page).toHaveURL(/\/portal\/tickets\/\?status=waiting$/);
});

test('the home counters open the list with their status selected', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  for (const [path, label] of [
    ['waiting', 'Esperando tu respuesta'],
    ['open', 'Abiertos'],
    ['resolved', 'Resueltos'],
  ] as const) {
    await page.goto(`/portal/tickets/?status=${path}`);
    await expect(page.getByRole('combobox', { name: 'Estado' })).toContainText(label);
  }
  await page.goto('/portal/tickets/?status=waiting');
  await expect(page.getByRole('table').getByRole('row')).toHaveCount(2);
  await expect(page.getByRole('table')).toContainText('TK-1003');
});

test('an address with not valid values shows the defaults and every ticket', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.goto('/portal/tickets/?status=bogus&kind=x&project=%25%25&unread=yes');
  await expect(page.getByRole('combobox', { name: 'Estado' })).toContainText('Todos');
  await expect(page.getByRole('table').getByRole('row')).toHaveCount(5);
});

test('a plain address is kept and a reset filter leaves the bare address', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.goto('/portal/tickets/');
  await expect(page.getByRole('table').getByRole('row')).toHaveCount(5);
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);

  await page.getByRole('combobox', { name: 'Estado' }).click();
  await page.getByRole('option', { name: 'Esperando tu respuesta', exact: true }).click();
  await expect(page).toHaveURL(/\?status=waiting$/);
  await page.getByRole('combobox', { name: 'Estado' }).click();
  await page.getByRole('option', { name: 'Todos', exact: true }).click();
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);
});

test('a filtered address loads filtered, and the search waits for its rest', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.goto('/portal/tickets/?status=waiting');
  await expect(page.getByRole('table').getByRole('row')).toHaveCount(2);
  await page.reload();
  await expect(page.getByRole('table').getByRole('row')).toHaveCount(2);

  await page.goto('/portal/tickets/');
  await page.getByRole('searchbox').or(page.getByRole('textbox')).first().fill('  TK-1003 ');
  await expect(page).toHaveURL(/\/portal\/tickets\/\?q=TK-1003$/);
});
