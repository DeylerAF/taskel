import { SEED } from './support/accounts';
import { seedPassword, uniqueSuffix } from './support/config';
import { acmeBug } from './support/tickets';
import { expect, test } from './support/test';
import { signIn } from './support/ui';

// The activity panel of a ticket (docs/milestones/M4-dashboard.md, Carried over from M3, item 10).

test('the activity panel of a ticket reads its rows in one request, by the ticket key', async ({
  page,
  request,
}) => {
  const ticket = await acmeBug(request, `The activity panel ${uniqueSuffix()}`);

  // The keys of every activity request the page sends.
  const keys: (string | null)[] = [];
  page.on('request', (sent) => {
    const url = new URL(sent.url());
    if (url.pathname === '/api/v1/activity') {
      keys.push(url.searchParams.get('entity_key'));
    }
  });

  await signIn(page, SEED.member.email, seedPassword());
  await page.goto(`/tickets/view/?id=${ticket.key}`);
  const activity = page.getByRole('region', { name: 'Actividad', exact: true });
  await expect(activity.getByText('Ticket creado', { exact: true })).toBeVisible();
  expect(keys.filter((key) => key === ticket.key)).toHaveLength(1);

  // A change of status is one more row, and the panel shows it.
  await page.getByRole('combobox', { name: 'Estado', exact: true }).click();
  await page.getByRole('option', { name: 'En curso', exact: true }).click();
  await expect(page.getByText('Ticket guardado.', { exact: true })).toBeVisible();
  await expect(activity.getByText('Campos cambiados: Estado', { exact: true })).toBeVisible();
});
