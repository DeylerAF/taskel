import { SEED } from './support/accounts';
import { seedPassword, uniqueSuffix } from './support/config';
import { acmeBug, staffReplies } from './support/tickets';
import { expect, test } from './support/test';
import { signIn } from './support/ui';

// The earlier messages of a long ticket, in the staff view and in the portal (docs/milestones/M4-dashboard.md, Carried over from
// M3, item 11). The replies are written through the API as the staff member.

test('a long thread shows its newest replies, and the earlier ones come on request without moving what the reader looks at', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const ticket = await acmeBug(request, `A long thread ${suffix}`);
  await staffReplies(request, ticket.key, 55, suffix);

  await signIn(page, SEED.member.email, seedPassword());
  await page.goto(`/tickets/view/?id=${ticket.key}`);
  await expect(page.getByText(`Respuesta 55 ${suffix}`, { exact: true })).toBeVisible();
  await expect(page.getByText(`Respuesta 1 ${suffix}`, { exact: true })).toHaveCount(0);
  await expect(
    page.getByText('Se muestran los 50 mensajes más recientes de 55.', { exact: true }),
  ).toBeVisible();

  // The reply that is shown first must keep its place on the screen when the earlier ones come in above it.
  const show = page.getByRole('button', { name: 'Mostrar mensajes anteriores', exact: true });
  await show.scrollIntoViewIfNeeded();
  const first = page.getByRole('listitem').filter({ hasText: `Respuesta 6 ${suffix}` });
  const before = await first.boundingBox();
  if (!before) {
    throw new Error('the first shown reply is not on the screen');
  }
  await show.click();
  await expect(page.getByText(`Respuesta 1 ${suffix}`, { exact: true })).toBeVisible();
  await expect(show).toHaveCount(0);
  await expect(
    page.getByText('Se muestran los 50 mensajes más recientes de 55.', { exact: true }),
  ).toHaveCount(0);
  const after = await first.boundingBox();
  if (!after) {
    throw new Error('the first shown reply left the screen');
  }
  expect(Math.abs(after.y - before.y)).toBeLessThanOrEqual(2);
});

test('a client reads the earlier messages of a long ticket on request in the portal', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const ticket = await acmeBug(request, `A long client thread ${suffix}`);
  await staffReplies(request, ticket.key, 55, suffix);

  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.goto(`/portal/tickets/view/?id=${ticket.key}`);
  await expect(page.getByText(`Respuesta 55 ${suffix}`, { exact: true })).toBeVisible();
  await expect(page.getByText(`Respuesta 1 ${suffix}`, { exact: true })).toHaveCount(0);

  const show = page.getByRole('button', { name: 'Mostrar mensajes anteriores', exact: true });
  await show.click();
  await expect(page.getByText(`Respuesta 1 ${suffix}`, { exact: true })).toBeVisible();
  await expect(show).toHaveCount(0);
});
