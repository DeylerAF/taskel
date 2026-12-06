import type { Page } from '@playwright/test';
import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiCreateToken, apiCreateUser, apiSignIn } from './support/api';
import { baseUrl, seedPassword, uniqueSuffix } from './support/config';
import { capture, mainNavigation, signIn, signOut } from './support/ui';

// Captures each main screen as target/e2e/screens/<number>-<screen>.png, so that the layout and the wording can be
// read after a run (docs/milestones/M1-identity.md, Tests). The screens are read by people, not compared by pixels.

const settingsNavigation = (page: Page) =>
  page.getByRole('navigation', { name: 'Secciones de ajustes' });

test('the sign-in, invitation and not-found screens', async ({
  page,
  browser,
  request,
  cspWatch,
}) => {
  // The web sign-in page shows the server status only when the server is unreachable or degraded (M2-D).
  const health = page.waitForResponse(
    (response) => new URL(response.url()).pathname === '/healthz',
  );
  await page.goto('/login/');
  await health;
  await expect(page.getByText('Iniciar sesión', { exact: true })).toBeVisible();
  await expect(page.getByText('Estado del servidor', { exact: true })).toHaveCount(0);
  await capture(page, '01-login');

  await page.goto('/invite/');
  await expect(page.getByText('Enlace no válido', { exact: true })).toBeVisible();
  await capture(page, '02-invite-unusable');

  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  const suffix = uniqueSuffix();
  const created = await apiCreateUser(request, adminToken, {
    email: `screen.${suffix}@taskel.test`,
    name: `Pantalla ${suffix}`,
    kind: 'staff',
    role: 'member',
  });
  const fresh = await browser.newContext({ baseURL: baseUrl() });
  await cspWatch.watch(fresh);
  try {
    const invitee = await fresh.newPage();
    await invitee.goto(created.invite_url);
    await expect(invitee.getByText('Activa tu cuenta', { exact: true })).toBeVisible();
    await capture(invitee, '03-invite');
  } finally {
    await fresh.close();
  }

  await page.goto('/nope/');
  await expect(
    page.getByRole('heading', { name: 'Página no encontrada', exact: true }),
  ).toBeVisible();
  await capture(page, '04-not-found');
});

test('the administrator screens', async ({ page, request }) => {
  // One personal token, so that the token screen shows a row.
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  await apiCreateToken(request, adminToken, 'Script de facturación', 90);

  await signIn(page, SEED.admin.email, seedPassword());
  await expect(page.getByRole('heading', { name: `Hola, ${SEED.admin.name}` })).toBeVisible();
  await capture(page, '05-staff-home');

  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Usuarios', exact: true, level: 1 }),
  ).toBeVisible();
  await expect(
    page.getByRole('table').getByText(SEED.acmeUser.email, { exact: true }),
  ).toBeVisible();
  await capture(page, '06-users');

  await mainNavigation(page).getByRole('link', { name: 'Clientes', exact: true }).click();
  await expect(page.getByRole('link', { name: 'Acme', exact: true })).toBeVisible();
  await capture(page, '07-clients');

  await page.getByRole('link', { name: 'Acme', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Acme', exact: true, level: 1 })).toBeVisible();
  await expect(
    page.getByRole('table').getByText(SEED.acmeUser.email, { exact: true }),
  ).toBeVisible();
  await capture(page, '08-client-detail');

  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await expect(page.locator('#profile-name')).toHaveValue(SEED.admin.name);
  await capture(page, '09-settings-profile');

  await settingsNavigation(page).getByRole('link', { name: 'Sesiones', exact: true }).click();
  await expect(page.getByText('Sesiones abiertas', { exact: true })).toBeVisible();
  // A narrow table must not push its actions out of the card: the revoke action stays on screen.
  await expect(page.getByRole('button', { name: 'Revocar', exact: true }).first()).toBeInViewport();
  await capture(page, '10-settings-sessions');

  await settingsNavigation(page)
    .getByRole('link', { name: 'Tokens personales', exact: true })
    .click();
  await expect(page.getByRole('button', { name: 'Crear token', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Revocar', exact: true }).first()).toBeInViewport();
  await capture(page, '11-settings-tokens');
});

test('the member and client screens', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();
  await expect(
    page.getByText('Solo los administradores pueden crear usuarios ni cambiar sus datos.'),
  ).toBeVisible();
  await capture(page, '12-member-users');

  await signOut(page);
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  await expect(page.getByRole('heading', { name: `Hola, ${SEED.acmeAdmin.name}` })).toBeVisible();
  await capture(page, '13-portal-home');

  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Usuarios de Acme', exact: true })).toBeVisible();
  await capture(page, '14-portal-users');
});
