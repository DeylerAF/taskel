import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { baseUrl, seedPassword, uniqueSuffix } from './support/config';
import { signIn } from './support/ui';

// An administrator creates a client and a user; the invitation link is accepted in a fresh browser context, and the
// new user signs in afterwards (docs/milestones/M1-identity.md, e2e).

test('an administrator invites a client user, the link is accepted in a fresh context and the user signs in', async ({
  page,
  browser,
  cspWatch,
}) => {
  const suffix = uniqueSuffix();
  const clientName = `Initech ${suffix}`;
  const userName = `Invitada ${suffix}`;
  const userEmail = `invitee.${suffix}@initech.test`;
  const password = `invitee-${suffix}-password`;

  await signIn(page, SEED.admin.email, seedPassword());
  await page.getByRole('link', { name: 'Clientes', exact: true }).click();
  await expect(page).toHaveURL(/\/clients\/$/);

  // A new client: the identifier is left empty, so the server derives it from the name.
  await page.getByRole('button', { name: 'Nuevo cliente', exact: true }).click();
  await page.locator('#create-client-name').fill(clientName);
  await page.getByRole('button', { name: 'Crear cliente', exact: true }).click();
  await expect(page.getByText('Cliente creado.')).toBeVisible();
  await page.getByRole('link', { name: clientName, exact: true }).click();
  await expect(page).toHaveURL(/\/clients\/view\/\?id=/);
  await expect(page.getByRole('heading', { name: clientName, exact: true })).toBeVisible();

  // A client user of that client, with the role of a plain user.
  await page.getByRole('button', { name: 'Añadir usuario', exact: true }).click();
  await page.locator('#client-user-email').fill(userEmail);
  await page.locator('#client-user-name').fill(userName);
  await page.locator('#client-user-role').click();
  await page.getByRole('option', { name: 'Usuario del cliente', exact: true }).click();
  await page.getByRole('button', { name: 'Crear usuario', exact: true }).click();
  await expect(page.getByText('Usuario creado.')).toBeVisible();

  // The invitation link is shown once, in a dialog.
  const dialog = page.getByRole('dialog', { name: 'Enlace de acceso' });
  const inviteLink = await dialog.getByLabel('Enlace de acceso').inputValue();
  expect(inviteLink.startsWith(`${baseUrl()}/invite/#token=`)).toBe(true);
  await dialog.getByRole('button', { name: 'Ya lo he copiado', exact: true }).click();

  const row = page.getByRole('row').filter({ hasText: userEmail });
  await expect(row.getByText('Pendiente de activar')).toBeVisible();

  // The link is opened in a browser context that has no session, sets the password and signs the person in.
  const fresh = await browser.newContext({ baseURL: baseUrl() });
  await cspWatch.watch(fresh);
  try {
    const invitee = await fresh.newPage();
    await invitee.goto(inviteLink);
    await expect(invitee.getByText('Activa tu cuenta', { exact: true })).toBeVisible();
    await expect(invitee.getByText(userEmail, { exact: true })).toBeVisible();
    await invitee.locator('#invite-password').fill(password);
    await invitee.locator('#invite-confirm').fill(password);
    await invitee.getByRole('button', { name: 'Guardar y entrar', exact: true }).click();
    await expect(invitee).toHaveURL(/\/portal\/$/);
    await expect(invitee.getByRole('heading', { name: `Hola, ${userName}` })).toBeVisible();
  } finally {
    await fresh.close();
  }

  // The administrator sees the account as active now, without the pending badge.
  await page.reload();
  await expect(row).toBeVisible();
  await expect(row.getByText('Pendiente de activar')).toHaveCount(0);

  // And the new user signs in later with the password it chose.
  const later = await browser.newContext({ baseURL: baseUrl() });
  await cspWatch.watch(later);
  try {
    const returning = await later.newPage();
    await signIn(returning, userEmail, password);
    await expect(returning).toHaveURL(/\/portal\/$/);
    await expect(returning.getByRole('heading', { name: `Hola, ${userName}` })).toBeVisible();
  } finally {
    await later.close();
  }
});
