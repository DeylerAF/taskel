import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { apiAcceptInvite, apiCreateUser, apiFindUser, apiSignIn, bearer } from './support/api';
import { capture, mainNavigation, signIn } from './support/ui';

// What each role sees and may do on screen, and what the server answers to the same caller
// (docs/permissions.md; docs/milestones/M1-identity.md, Permissions).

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
    page.getByText('Tu perfil no permite crear usuarios ni cambiar sus datos.'),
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
  await expect(page.getByText('Tu perfil no permite crear ni cambiar clientes.')).toBeVisible();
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

test('an administrator makes a profile and gives it to a person with a partial scope', async ({
  page,
  request,
}) => {
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const email = 'limited@taskel.test';
  const created = await apiCreateUser(request, admin, {
    email,
    name: 'Lia Limitada',
    kind: 'staff',
    role: 'member',
    client_id: null,
  });
  await apiAcceptInvite(request, created.invite_url, seedPassword());

  // The profile: a copy of Desarrollador that also corrects the time of others.
  await signIn(page, SEED.admin.email, seedPassword());
  await expect(page).toHaveURL(/\/dashboard\/$/);
  await page.goto('/settings/administration/profiles/');
  const developer = page.getByRole('listitem', { name: 'Desarrollador', exact: true });
  await expect(developer.getByRole('button', { name: 'Editar', exact: true })).toHaveCount(0);
  await developer.getByRole('button', { name: 'Hacer una copia', exact: true }).click();
  const form = page.getByRole('dialog');
  await form.getByLabel('Nombre', { exact: true }).fill('Desarrollo externo');
  await expect(form.getByLabel('Responder al cliente', { exact: true })).not.toBeChecked();
  await form.getByLabel('Corregir horas de otros', { exact: true }).check();
  await capture(page, 'profile-form');
  await form.getByRole('button', { name: 'Guardar', exact: true }).click();
  const external = page.getByRole('listitem', { name: 'Desarrollo externo', exact: true });
  await expect(external).toContainText('Corregir horas de otros');
  await capture(page, 'profiles');

  // The person gets it, for Acme alone.
  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();
  const row = page.getByRole('row').filter({ hasText: email });
  await expect(row).toContainText('Miembro');
  await row.getByRole('button', { name: 'Más acciones de Lia Limitada', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Editar', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Perfil', { exact: true }).click();
  await page.getByRole('option', { name: 'Administrador', exact: true }).click();
  await expect(dialog.getByText('Este perfil necesita acceso a todo.')).toBeVisible();
  await expect(dialog.getByLabel('Alcance', { exact: true })).toBeDisabled();
  await dialog.getByLabel('Perfil', { exact: true }).click();
  await page.getByRole('option', { name: 'Desarrollo externo', exact: true }).click();
  await dialog.getByLabel('Alcance', { exact: true }).click();
  await page.getByRole('option', { name: 'Solo algunos clientes o proyectos' }).click();
  await dialog.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(dialog.getByText('Elige al menos un cliente o un proyecto.')).toBeVisible();
  await dialog.getByLabel('Acme', { exact: true }).check();
  await capture(page, 'user-access');
  await dialog.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(row).toContainText('Desarrollo externo · acceso parcial');

  // A profile in use stays, and the own account keeps its access.
  await page.goto('/settings/administration/profiles/');
  await expect(external).toContainText('1 persona');
  await expect(external.getByRole('button', { name: 'Eliminar', exact: true })).toHaveCount(0);
  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();
  const own = page.getByRole('row').filter({ hasText: SEED.admin.email });
  await own
    .getByRole('button', { name: `Más acciones de ${SEED.admin.name}`, exact: true })
    .click();
  await page.getByRole('menuitem', { name: 'Editar', exact: true }).click();
  await expect(page.getByRole('dialog').getByLabel('Perfil', { exact: true })).toBeDisabled();
});

test('a person with a partial scope sees only that part, and the screen offers what the profile allows', async ({
  browser,
  request,
}) => {
  const page = await (await browser.newContext()).newPage();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const clients = (await (
    await request.get('/api/v1/clients?limit=200', { headers: bearer(admin) })
  ).json()) as { items: { id: string; name: string }[] };
  const idOf = (name: string) => clients.items.find((client) => client.name === name)?.id ?? '';
  // A client of its own: the portal's tests count the tickets of Acme.
  const organisation = await request.post('/api/v1/clients', {
    headers: bearer(admin),
    data: { name: 'Initech' },
  });
  expect(organisation.status()).toBe(201);
  const own = ((await organisation.json()) as { id: string }).id;
  const ticketOf = async (client: string, title: string) => {
    const answer = await request.post('/api/v1/tickets', {
      headers: bearer(admin),
      data: { client_id: client, kind: 'bug', title, description: 'Se ve mal al entrar.' },
    });
    expect(answer.status()).toBe(201);
    return ((await answer.json()) as { key: string }).key;
  };
  const mine = await ticketOf(own, 'Perfil: el carrito de Initech');
  const other = await ticketOf(idOf('Globex'), 'Perfil: el carrito de Globex');

  // The ready profile Desarrollador, for that client alone.
  const profiles = (await (
    await request.get('/api/v1/profiles', { headers: bearer(admin) })
  ).json()) as { items: { id: string; builtin: string | null }[] };
  const profileOf = (builtin: string) =>
    profiles.items.find((profile) => profile.builtin === builtin)?.id ?? '';
  const email = 'dev-initech@taskel.test';
  const created = await apiCreateUser(request, admin, {
    email,
    name: 'Dani Dev',
    kind: 'staff',
    role: 'member',
    client_id: null,
    profile_id: profileOf('developer'),
    scope: { all: false, clients: [own] },
  });
  await apiAcceptInvite(request, created.invite_url, seedPassword());

  await signIn(page, email, seedPassword());
  await expect(page.getByRole('heading', { name: 'Indicadores', exact: true })).toBeVisible();
  // No reports: neither the team's time nor the person filter.
  await expect(page.locator('#dashboard-person')).toHaveCount(0);
  await expect(page.locator('#dashboard-time-title')).toHaveCount(0);

  await mainNavigation(page)
    .getByRole('link', { name: /^Tickets/ })
    .click();
  await page.locator('#inbox-search').fill('Perfil: el carrito');
  await expect(page.getByRole('link', { name: mine, exact: true })).toBeVisible();
  await expect(page.getByRole('link', { name: other, exact: true })).toHaveCount(0);
  await page.goto(`/tickets/view/?id=${other}`);
  await expect(page.getByRole('main').getByRole('alert')).toBeVisible();

  // A developer writes a draft; the reply that goes at once is not on offer, and the draft has no send button.
  await page.goto(`/tickets/view/?id=${mine}`);
  await page.locator('#composer-mode').click();
  await expect(page.getByRole('option')).toHaveCount(2);
  await page.keyboard.press('Escape');
  await page.locator('#composer-body').fill('Ya está corregido.');
  await page.getByRole('button', { name: 'Guardar borrador', exact: true }).click();
  const draft = page.getByRole('listitem').filter({ hasText: 'Ya está corregido.' });
  await expect(draft).toBeVisible();
  await expect(draft.getByRole('button', { name: 'Enviar', exact: false })).toHaveCount(0);
  await expect(page.locator('#ticket-side-files')).toHaveCount(0);
  await capture(page, 'ticket-developer');

  // With the profile that only reads, the open session loses every control at once.
  const person = await apiFindUser(request, admin, email);
  const changed = await request.patch(`/api/v1/users/${person.id}`, {
    headers: bearer(admin),
    data: { profile_id: profileOf('reader') },
  });
  expect(changed.status()).toBe(200);
  await page.reload();
  await expect(page.locator('#ticket-status')).toBeDisabled();
  await expect(page.locator('#composer-body')).toHaveCount(0);
  await expect(draft.getByRole('button')).toHaveCount(0);
  await page.goto('/tickets/new/');
  await expect(page.getByText('Acceso no permitido', { exact: true })).toBeVisible();
  await page.goto('/settings/administration/profiles/');
  await expect(page.getByText('Acceso no permitido', { exact: true })).toBeVisible();
  await page.context().close();
});
