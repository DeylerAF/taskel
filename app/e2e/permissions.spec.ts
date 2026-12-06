import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { apiFindUser, apiSignIn, bearer } from './support/api';
import { mainNavigation, signIn } from './support/ui';

// What each role sees and may do on screen, and what the server answers to the same caller
// (docs/milestones/M1-identity.md, Permissions).

test('a client administrator sees only the users of their own organisation', async ({
  page,
  request,
}) => {
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  await expect(page).toHaveURL(/\/portal\/$/);
  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();

  await expect(page).toHaveURL(/\/portal\/users\/$/);
  await expect(page.getByRole('heading', { name: 'Usuarios de Acme', exact: true })).toBeVisible();
  const table = page.getByRole('table');
  await expect(table.getByText(SEED.acmeAdmin.email, { exact: true })).toBeVisible();
  await expect(table.getByText(SEED.acmeUser.email, { exact: true })).toBeVisible();
  for (const other of [SEED.globexAdmin, SEED.globexUser, SEED.admin, SEED.member]) {
    await expect(table.getByText(other.email, { exact: true })).toHaveCount(0);
  }
  await expect(page.getByRole('main').getByText('Globex', { exact: true })).toHaveCount(0);
  // The seeded accounts have a password, so their row offers no new link: a reset of such an account is for staff.
  const acmeUserRow = table.getByRole('row').filter({ hasText: SEED.acmeUser.email });
  await expect(acmeUserRow).toHaveCount(1);
  await expect(acmeUserRow.getByRole('button', { name: 'Nuevo enlace', exact: true })).toHaveCount(
    0,
  );

  // The server agrees: an account of another organisation is not found, whatever the caller asks for.
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  const globexUser = await apiFindUser(request, adminToken, SEED.globexUser.email);
  const acmeToken = await apiSignIn(request, SEED.acmeAdmin.email, seedPassword());
  const answer = await request.get(`/api/v1/users/${globexUser.id}`, {
    headers: bearer(acmeToken),
  });
  expect(answer.status()).toBe(404);

  // A reset of an account with a password is for staff: the same client administrator is forbidden it.
  const acmeUser = await apiFindUser(request, adminToken, SEED.acmeUser.email);
  const reset = await request.post(`/api/v1/users/${acmeUser.id}/invite`, {
    headers: bearer(acmeToken),
  });
  expect(reset.status()).toBe(403);
});

test('a member reads the staff lists without any create or edit control', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  await expect(page).toHaveURL(/\/dashboard\/$/);

  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Usuarios', exact: true, level: 1 }),
  ).toBeVisible();
  await expect(
    page.getByText('Solo los administradores pueden crear usuarios ni cambiar sus datos.'),
  ).toBeVisible();
  await expect(page.getByRole('button', { name: 'Nuevo usuario', exact: true })).toHaveCount(0);
  await expect(
    page.getByRole('table').getByText(SEED.acmeUser.name, { exact: true }),
  ).toBeVisible();
  await expect(page.getByRole('table').getByRole('button')).toHaveCount(0);

  await mainNavigation(page).getByRole('link', { name: 'Clientes', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Clientes', exact: true, level: 1 }),
  ).toBeVisible();
  await expect(
    page.getByText('Solo los administradores pueden crear o cambiar clientes.'),
  ).toBeVisible();
  await expect(page.getByRole('button', { name: 'Nuevo cliente', exact: true })).toHaveCount(0);
  await expect(page.getByRole('table').getByRole('button')).toHaveCount(0);

  await page.getByRole('link', { name: 'Acme', exact: true }).click();
  await expect(page).toHaveURL(/\/clients\/view\/\?id=/);
  await expect(page.getByRole('heading', { name: 'Acme', exact: true, level: 1 })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Añadir usuario', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Editar', exact: true })).toHaveCount(0);
  await expect(page.getByRole('table').getByRole('button')).toHaveCount(0);
});

test('an administrator has no deactivate action on their own account', async ({ page }) => {
  await signIn(page, SEED.admin.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();

  // The row actions sit in one menu per row (M2-D): the menu of the own account has no deactivate entry.
  const own = page.getByRole('row').filter({ hasText: SEED.admin.email });
  await expect(own).toBeVisible();
  await own
    .getByRole('button', { name: `Más acciones de ${SEED.admin.name}`, exact: true })
    .click();
  await expect(page.getByRole('menuitem', { name: 'Editar', exact: true })).toBeVisible();
  await expect(page.getByRole('menuitem', { name: 'Desactivar', exact: true })).toHaveCount(0);
  await page.keyboard.press('Escape');

  const other = page.getByRole('row').filter({ hasText: SEED.member.email });
  await other
    .getByRole('button', { name: `Más acciones de ${SEED.member.name}`, exact: true })
    .click();
  await expect(page.getByRole('menuitem', { name: 'Desactivar', exact: true })).toBeVisible();
});

test('a client user is kept to the portal and cannot open the staff pages', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await expect(page).toHaveURL(/\/portal\/$/);
  await expect(mainNavigation(page).getByRole('link')).toHaveText([
    'Inicio',
    /^Tickets/,
    'Ajustes',
  ]);

  for (const path of ['/clients/', '/users/', '/portal/users/']) {
    await page.goto(path);
    await expect(page).toHaveURL(/\/portal\/$/);
  }

  // Personal tokens are for staff only: the address sends the client user to the profile.
  await page.goto('/settings/tokens/');
  await expect(page).toHaveURL(/\/settings\/profile\/$/);
  await expect(page.getByRole('button', { name: 'Crear token', exact: true })).toHaveCount(0);

  // The own sessions are open to every kind of user.
  await page.goto('/settings/sessions/');
  await expect(page.getByText('Sesiones abiertas', { exact: true })).toBeVisible();
});
