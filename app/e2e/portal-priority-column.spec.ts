import type { Page } from '@playwright/test';
import type { ClientTicketList, TicketPriority } from '../src/types/api';
import { apiSignIn, bearer } from './support/api';
import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { expect, test } from './support/test';
import { mainNavigation, signIn } from './support/ui';

// TK-1029: the portal ticket table has a Priority column between Type and Project, with the same localized name the
// ticket page shows. The seed gives Acme's user the tickets TK-1001 to TK-1004.

const ES: Record<TicketPriority, string> = {
  low: 'Baja',
  medium: 'Media',
  high: 'Alta',
  urgent: 'Urgente',
};
const EN: Record<TicketPriority, string> = {
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  urgent: 'Urgent',
};

function waitForLocaleSave(page: Page) {
  return page.waitForResponse(
    (r) => r.url().endsWith('/api/v1/auth/me') && r.request().method() === 'PATCH',
  );
}

test('the portal list has a Priority column between Type and Project, in Spanish and English', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
  const response = await request.get('/api/v1/tickets?limit=50', { headers: bearer(token) });
  expect(response.status()).toBe(200);
  const { items } = (await response.json()) as ClientTicketList;
  expect(items.length).toBeGreaterThan(0);

  await signIn(page, SEED.acmeUser.email, seedPassword());
  await mainNavigation(page)
    .getByRole('link', { name: /^Tickets/ })
    .click();
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);

  const table = page.getByRole('table');
  const headers = table.getByRole('columnheader');
  await expect(headers).toHaveText([
    'Clave',
    'Título',
    'Tipo',
    'Prioridad',
    'Proyecto',
    'Estado',
    'Actualizado',
  ]);

  for (const item of items) {
    const row = table.getByRole('row').filter({ hasText: item.key });
    await expect(row.getByRole('cell')).toHaveCount(7);
    await expect(row.getByRole('cell').nth(3)).toHaveText(ES[item.priority]);
    await expect(row.getByRole('cell').nth(3)).toHaveCSS('white-space', 'nowrap');
  }

  await page.getByRole('button', { name: 'Cuenta y preferencias', exact: true }).click();
  const savedEn = waitForLocaleSave(page);
  await page.getByRole('menuitemradio', { name: 'English', exact: true }).click();
  expect((await savedEn).ok()).toBe(true);
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');

  await expect(headers).toHaveText([
    'Key',
    'Title',
    'Type',
    'Priority',
    'Project',
    'Status',
    'Updated',
  ]);
  for (const item of items) {
    const row = table.getByRole('row').filter({ hasText: item.key });
    await expect(row.getByRole('cell').nth(3)).toHaveText(EN[item.priority]);
  }

  // The language is saved on the shared seeded account: set it back for the tests that follow.
  await page.getByRole('button', { name: 'Account and preferences', exact: true }).click();
  const savedEs = waitForLocaleSave(page);
  await page.getByRole('menuitemradio', { name: 'Español', exact: true }).click();
  expect((await savedEs).ok()).toBe(true);
  await expect(page.locator('html')).toHaveAttribute('lang', 'es');
});

test('the portal home shows the Priority column in the recent tickets', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
  const response = await request.get('/api/v1/tickets?limit=50', { headers: bearer(token) });
  expect(response.status()).toBe(200);
  const { items } = (await response.json()) as ClientTicketList;
  const contactForm = items.find((item) => item.title === 'The contact form goes blank');
  expect(contactForm?.priority).toBe('high');

  await signIn(page, SEED.acmeUser.email, seedPassword());
  const table = page.getByRole('table');
  await expect(table.getByRole('columnheader').nth(3)).toHaveText('Prioridad');
  await expect(table.getByRole('columnheader').nth(4)).toHaveText('Proyecto');
  const row = table.getByRole('row').filter({ hasText: 'The contact form goes blank' });
  await expect(row.getByRole('cell')).toHaveCount(7);
  await expect(row.getByRole('cell').nth(3)).toHaveText('Alta');
});
