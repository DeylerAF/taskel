import type { Locator, Page } from '@playwright/test';
import type { SummaryDto } from '../src/types/api';
import { SEED } from './support/accounts';
import { apiSignIn } from './support/api';
import { seedPassword } from './support/config';
import { apiGet, countText, type Range, query } from './support/reports';
import { expect, test } from './support/test';
import { signIn } from './support/ui';

// The captions that carry a count of the staff dashboard (docs/milestones/M6-assistant.md, item 10). The basis of a response time
// reads "Sobre 1 ticket" for one ticket and "Sobre 4 tickets" for more; zero takes the plural in Spanish and in English. The figures
// are the report's.

/** The tile of a headline figure, by its label: the card that holds the label. */
function tileOf(page: Page, label: string): Locator {
  return page.locator('[data-slot="card"]', { has: page.getByText(label, { exact: true }) });
}

/** The words of the basis that a count of tickets reads: the singular for one, the plural for every other count. */
function basisOf(count: number): string {
  return `Sobre ${countText(count)} ${count === 1 ? 'ticket' : 'tickets'}`;
}

test('the basis of the response times counts the tickets in the singular for one and in the plural otherwise', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  // The default range: the current week, as the page opens it.
  const summary = await apiGet<SummaryDto>(request, token, '/api/v1/reports/summary');

  await signIn(page, SEED.admin.email, seedPassword());
  await expect(
    page.getByRole('heading', { name: `Hola, ${SEED.admin.name}`, exact: true }),
  ).toBeVisible();
  await expect(tileOf(page, 'Primera respuesta (mediana)')).toContainText(
    basisOf(summary.tickets.first_response.count),
  );
  await expect(tileOf(page, 'Resolución (mediana)')).toContainText(
    basisOf(summary.tickets.resolution.count),
  );
});

test('a range with no ticket reads "Sobre 0 tickets", the plural of zero', async ({
  page,
  request,
}) => {
  // No ticket is answered or resolved in 2099, so the count is zero whatever the seed holds.
  const range: Range = { from: '2099-01-05', to: '2099-01-11' };
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const summary = await apiGet<SummaryDto>(
    request,
    token,
    `/api/v1/reports/summary?${query(range)}`,
  );
  expect(summary.tickets.first_response.count).toBe(0);

  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto(`/dashboard/?range=custom&from=${range.from}&to=${range.to}`);
  await expect(tileOf(page, 'Primera respuesta (mediana)')).toContainText('Sobre 0 tickets');
  await expect(tileOf(page, 'Resolución (mediana)')).toContainText('Sobre 0 tickets');
});
