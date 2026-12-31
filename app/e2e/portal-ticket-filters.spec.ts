import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { expect, test } from './support/test';
import { mainNavigation, signIn } from './support/ui';

// TK-1030: the filters of the portal's ticket list live in its address, so opening a ticket and pressing Back keeps them.
// The seed: Acme's user sees TK-1001 to TK-1004; TK-1003 waits for the client; TK-1001 is an unread bug of WEB.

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
  for (const [param, label] of [
    ['waiting', 'Esperando tu respuesta'],
    ['open', 'Abiertos'],
    ['resolved', 'Resueltos'],
  ] as const) {
    await page.goto('/portal/');
    await page.getByRole('link', { name: new RegExp(`^${label}`) }).click();
    await expect(page).toHaveURL(new RegExp(`/portal/tickets/\\?status=${param}$`));
    await expect(page.getByRole('combobox', { name: 'Estado' })).toContainText(label);
    if (param === 'waiting') {
      await expect(page.getByRole('table').getByRole('row')).toHaveCount(2);
      await expect(page.getByRole('table')).toContainText('TK-1003');
    }
  }
});

test('kind, project, search and unread survive opening a ticket and Back', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.goto('/portal/tickets/');
  const table = page.getByRole('table');
  await expect(table.getByRole('row')).toHaveCount(5);

  await page.getByRole('combobox', { name: 'Tipo' }).click();
  await page.getByRole('option', { name: 'Error', exact: true }).click();
  await page.getByRole('combobox', { name: 'Proyecto' }).click();
  await page.getByRole('option', { name: /^WEB/ }).click();
  await page.getByRole('switch', { name: 'Solo sin leer' }).click();
  await page.getByRole('searchbox').fill('TK-1001');
  const filtered = /\/portal\/tickets\/\?kind=bug&project=WEB&q=TK-1001&unread=1$/;
  await expect(page).toHaveURL(filtered);
  await expect(table.getByRole('row')).toHaveCount(2);
  await expect(table).toContainText('TK-1001');

  // Opening the unread TK-1001 marks it read: wait for that before going Back.
  const markedRead = page.waitForResponse(
    (r) => r.request().method() === 'POST' && /\/api\/v1\/tickets\/TK-1001\/read/.test(r.url()),
  );
  await table
    .getByRole('link', { name: /TK-1001/ })
    .first()
    .click();
  await expect(page).not.toHaveURL(/\/portal\/tickets\/\?/);
  await markedRead;
  await page.goBack();

  await expect(page).toHaveURL(filtered);
  await expect(page.getByRole('combobox', { name: 'Tipo' })).toContainText('Error');
  await expect(page.getByRole('combobox', { name: 'Proyecto' })).toContainText('WEB');
  await expect(page.getByRole('switch', { name: 'Solo sin leer' })).toBeChecked();
  await expect(page.getByRole('searchbox')).toHaveValue('TK-1001');
  // TK-1001 is read now, so the restored "Solo sin leer" filter matches no ticket.
  await expect(page.getByText('No hay resultados con estos filtros.')).toBeVisible();
  await expect(table).toHaveCount(0);

  // With the switch off, kind, project and search still match TK-1001.
  await page.getByRole('switch', { name: 'Solo sin leer' }).click();
  await expect(page).toHaveURL(/\/portal\/tickets\/\?kind=bug&project=WEB&q=TK-1001$/);
  await expect(page.getByRole('table').getByRole('row')).toHaveCount(2);
  await expect(page.getByRole('table')).toContainText('TK-1001');
});

test('an address with not valid values shows the defaults and every ticket', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.goto('/portal/tickets/?status=bogus&kind=x&project=%25%25&unread=yes');
  await expect(page.getByRole('combobox', { name: 'Estado' })).toContainText('Todos');
  await expect(page.getByRole('combobox', { name: 'Tipo' })).toContainText('Todos los tipos');
  await expect(page.getByRole('combobox', { name: 'Proyecto' })).toContainText(
    'Todos los proyectos',
  );
  await expect(page.getByRole('switch', { name: 'Solo sin leer' })).not.toBeChecked();
  await expect(page.getByRole('table').getByRole('row')).toHaveCount(5);
  await expect(page.getByRole('alert').filter({ hasText: /\S/ })).toHaveCount(0);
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
  const address = '/portal/tickets/?status=open&kind=bug&project=WEB&q=TK-1001&unread=1';
  const table = page.getByRole('table');
  for (const load of [() => page.goto(address), () => page.reload()]) {
    await load();
    await expect(page.getByRole('combobox', { name: 'Estado' })).toContainText('Abiertos');
    await expect(page.getByRole('combobox', { name: 'Tipo' })).toContainText('Error');
    await expect(page.getByRole('combobox', { name: 'Proyecto' })).toContainText('WEB');
    await expect(page.getByRole('switch', { name: 'Solo sin leer' })).toBeChecked();
    await expect(page.getByRole('searchbox')).toHaveValue('TK-1001');
    await expect(table.getByRole('row')).toHaveCount(2);
    await expect(table).toContainText('TK-1001');
  }

  await page.goto('/portal/tickets/');
  await expect(table.getByRole('row')).toHaveCount(5);
  await page.getByRole('searchbox').fill('  TK-1003 ');
  // Fewer than 300 ms since the last key: the address has not changed yet.
  expect(page.url()).toMatch(/\/portal\/tickets\/$/);
  await expect(page).toHaveURL(/\/portal\/tickets\/\?q=TK-1003$/);
  await expect(table.getByRole('row')).toHaveCount(2);
  await expect(table).toContainText('TK-1003');
});
