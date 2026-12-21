import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { seedPassword, standInUrl, uniqueSuffix } from './support/config';
import { acmeBug } from './support/tickets';
import { capture, signIn } from './support/ui';

// Settings → Administration → Webhooks (docs/webhooks.md). The address is the stand-in's, which answers 404 to a delivery: a
// delivery that another application accepts, its signature and the retries are tests of the server.

test('an administrator adds a webhook, sees its secret once, reads its deliveries and deletes it', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const label = `Avisos ${suffix}`;

  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto('/settings/administration/webhooks/');
  await page.getByRole('button', { name: 'Añadir webhook', exact: true }).click();
  const adding = page.getByRole('dialog');
  await adding.getByLabel('Nombre', { exact: true }).fill(label);

  // The form names what is missing, and the server refuses an address inside a private network.
  await adding.getByLabel('Dirección', { exact: true }).fill('https://10.0.0.1/hook');
  await adding.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(adding.getByText('Elige al menos un cambio.', { exact: true })).toBeVisible();
  await adding.getByLabel('Ticket creado', { exact: true }).check();
  await adding.getByLabel('Una IA lee estos cambios', { exact: true }).click();
  await adding.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(adding.getByText(/^El servidor no acepta esta dirección\./)).toBeVisible();
  await capture(page, '80-admin-webhook-form');

  const url = `${standInUrl()}/webhook-${suffix}`;
  await adding.getByLabel('Dirección', { exact: true }).fill(url);
  await adding.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  const secretField = page.getByLabel('Secreto de firma', { exact: true });
  await expect(secretField).toHaveValue(/^whsec_/);
  const secret = await secretField.inputValue();
  const row = page.getByRole('listitem').filter({ hasText: label });
  await expect(row).toContainText(url);
  await capture(page, '81-admin-webhooks');

  // The secret goes with the notice, and a reload does not bring it back.
  await page.getByRole('button', { name: 'Ya lo he guardado', exact: true }).click();
  await expect(secretField).toHaveCount(0);
  await page.reload();
  await expect(row).toBeVisible();
  expect(await page.content()).not.toContain(secret);

  const ticket = await acmeBug(request, `Webhook ${suffix}`);
  await row.getByRole('button', { name: 'Entregas', exact: true }).click();
  const deliveries = page.getByRole('dialog');
  await expect(deliveries.getByText(ticket.key, { exact: true })).toBeVisible({ timeout: 15_000 });
  await expect(deliveries.getByText('La aplicación respondió 404.')).toBeVisible({
    timeout: 15_000,
  });
  await expect(deliveries.getByText('Pendiente', { exact: true })).toBeVisible();
  await capture(page, '82-admin-webhook-deliveries');
  await page.keyboard.press('Escape');

  await row.getByRole('button', { name: 'Desactivar', exact: true }).click();
  await expect(row.getByText('Inactivo', { exact: true })).toBeVisible();
  await row.getByRole('button', { name: 'Eliminar', exact: true }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Eliminar', exact: true })
    .click();
  await expect(row).toHaveCount(0);
});

test('a member cannot open the webhooks', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto('/settings/administration/webhooks/');
  await expect(page.getByRole('button', { name: 'Añadir webhook', exact: true })).toHaveCount(0);
  await expect(page.getByText(/permiso/i).first()).toBeVisible();
});
