import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { baseUrl, seedPassword, uniqueSuffix } from './support/config';
import { apiAcceptInvite, apiCreateUser, apiSignIn, bearer } from './support/api';
import { callTool } from './support/mcp';
import {
  CLIENT_HOST,
  CLIENT_NAME,
  catchCallback,
  exchangeCode,
  mcpStatus,
  scrollsSideways,
  startAuthorization,
} from './support/oauth';
import { capture, mainNavigation, signIn, submitSignIn } from './support/ui';

// Connecting Claude with an OAuth sign-in (docs/milestones/M5-oauth.md, Tests and App; milestone M5-D). The browser plays the staff
// member, and the test plays Claude's client: it starts the authorization request, catches the navigation to the loopback callback
// of the client, and exchanges the code. No browser window reaches a network address other than the suite's own server.

/** A phone, the width the narrow-screen checks of the suite use. */
const PHONE = { width: 390, height: 844 };

/** The window of the desktop checks, which the tests go back to after a phone check. */
const DESKTOP = { width: 1280, height: 800 };

/** The consent page: the title of a request that is waiting for an answer. */
const CONSENT_TITLE = '¿Conectar esta aplicación a Taskel?';

/** The request has run out or was answered: the consent page says so and offers no answer. */
const GONE_TITLE = 'Esta solicitud ya no está disponible';

/** A request that a newer connection of the same browser replaced: the page says so, and does not call the request gone. */
const REPLACED_TITLE = 'Esta solicitud se ha sustituido por otra más reciente';

/** The time line once this computer's clock says the request's time is up. The server, not the page, decides whether it works. */
const EXPIRED_BY_CLOCK =
  /Esta solicitud debía caducar a las .+, según el reloj de este ordenador\./;

/** Connect Claude: how long an approved application stays connected, and how long one without the permission lasts. */
const LIFETIME_ES =
  'Una aplicación aprobada sigue conectada hasta 90 días; después, vuelve a aprobarla. Sin el permiso «Seguir conectada», la conexión termina al cabo de una hora.';

test('a signed-out visitor is asked to sign in, and the sign-in returns to the same request', async ({
  page,
}) => {
  const started = await startAuthorization(page);
  await page.goto(started.consentUrl);
  await expect(page.getByText('Inicia sesión para continuar', { exact: true })).toBeVisible();
  const link = page.getByRole('link', { name: 'Iniciar sesión', exact: true });
  await expect(link).toHaveAttribute(
    'href',
    `/login/?next=${encodeURIComponent(`/oauth/consent/?request=${started.requestId}`)}`,
  );
  await capture(page, '70-consent-signed-out');
  await page.setViewportSize(PHONE);
  await capture(page, '81-consent-signed-out-phone');
  expect(await scrollsSideways(page), 'the sign-in notice scrolls sideways on a phone').toBe(false);
  await page.setViewportSize(DESKTOP);

  await link.click();
  await expect(page).toHaveURL(/\/login\/\?next=/);
  const answer = await submitSignIn(page, SEED.admin.email, seedPassword());
  expect(answer.status()).toBe(200);

  // The sign-in went back to this request: the same id is in the address, and the consent page shows it.
  await expect(page.getByText(CONSENT_TITLE, { exact: true })).toBeVisible();
  expect(new URL(page.url()).searchParams.get('request')).toBe(started.requestId);
  await expect(page.getByText(CLIENT_HOST, { exact: true })).toBeVisible();
});

test('the consent page shows the host, the name and the access, and Approve sends the code and the state back', async ({
  page,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());
  const started = await startAuthorization(page);
  await page.goto(started.consentUrl);

  await expect(page.getByText(CONSENT_TITLE, { exact: true })).toBeVisible();
  await expect(page.getByText(CLIENT_HOST, { exact: true })).toBeVisible();
  await expect(page.getByText(CLIENT_NAME, { exact: true })).toBeVisible();
  await expect(page.getByText('No verificado', { exact: true })).toBeVisible();
  await expect(page.getByText('Este ordenador (localhost)', { exact: true })).toBeVisible();
  await expect(
    page.getByText('Leer y cambiar proyectos, tareas, tiempo y tickets, como tú.', { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText('Seguir conectada hasta 90 días; después, vuelve a aprobarla.', { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText(`${SEED.admin.name} (${SEED.admin.email})`, { exact: true }),
  ).toBeVisible();
  await capture(page, '71-consent-staff-wide');

  await page.setViewportSize(PHONE);
  await expect(page.getByRole('button', { name: 'Aprobar', exact: true })).toBeVisible();
  await capture(page, '72-consent-staff-phone');
  expect(await scrollsSideways(page), 'the consent page scrolls sideways on a phone').toBe(false);

  const callback = catchCallback(page);
  await page.getByRole('button', { name: 'Aprobar', exact: true }).click();
  const answer = await callback;
  expect(answer.pathname).toBe('/callback');
  expect(answer.searchParams.get('code')).toMatch(/^qdc_/);
  expect(answer.searchParams.get('state')).toBe(started.state);
  expect(answer.searchParams.get('iss')).toBe(baseUrl());
  expect(answer.searchParams.has('error')).toBe(false);
});

test('Deny sends access_denied with the state, and the request is then no longer available', async ({
  page,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());
  const started = await startAuthorization(page);
  await page.goto(started.consentUrl);
  await expect(page.getByText(CONSENT_TITLE, { exact: true })).toBeVisible();

  const callback = catchCallback(page);
  await page.getByRole('button', { name: 'Rechazar', exact: true }).click();
  const answer = await callback;
  expect(answer.searchParams.get('error')).toBe('access_denied');
  expect(answer.searchParams.get('code')).toBeNull();
  expect(answer.searchParams.get('state')).toBe(started.state);
  expect(answer.searchParams.get('iss')).toBe(baseUrl());

  // The browser is still on its way to the callback: a page opened before it arrives is interrupted by it.
  await page.waitForURL((url) => url.pathname === '/callback');

  // The decision is final: the same address now says the request is gone, and offers no answer.
  await page.goto(started.consentUrl);
  await expect(page.getByText(GONE_TITLE, { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Aprobar', exact: true })).toHaveCount(0);
});

test('a client user is told that only the team can connect Claude, and has no Approve', async ({
  page,
}) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  const started = await startAuthorization(page);
  await page.goto(started.consentUrl);

  await expect(
    page.getByText('Solo el equipo puede conectar Claude', { exact: true }),
  ).toBeVisible();
  await expect(page.getByRole('button', { name: 'Aprobar', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Rechazar', exact: true })).toHaveCount(0);
  await capture(page, '73-consent-client-user');
  await page.setViewportSize(PHONE);
  await capture(page, '79-consent-client-user-phone');
  expect(await scrollsSideways(page), 'the client notice scrolls sideways on a phone').toBe(false);
});

test('an approved application acts as its staff member, is listed under Connected applications, and Disconnect ends it', async ({
  page,
  request,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());
  const started = await startAuthorization(page);
  await page.goto(started.consentUrl);
  const callback = catchCallback(page);
  await page.getByRole('button', { name: 'Aprobar', exact: true }).click();
  const answer = await callback;
  const issued = await exchangeCode(
    request,
    answer.searchParams.get('code') ?? '',
    started.verifier,
  );
  expect(issued.token_type).toBe('Bearer');
  expect(issued.expires_in).toBe(3600);
  expect(issued.scope).toBe('mcp offline_access');
  expect(issued.refresh_token?.startsWith('qdr_')).toBe(true);

  // The token reads the tools as the staff member, through the MCP address of the server.
  const me = await callTool(
    request,
    `${baseUrl()}/mcp`,
    issued.access_token,
    'get_me',
    {},
    'taskel-e2e-oauth/1.0',
  );
  expect(JSON.stringify(me)).toContain(SEED.admin.email);

  // Settings → Connected applications: the application is listed with its host, and its name is marked as not verified. The
  // browser is still on the loopback callback, which is not the application, so the test goes back to the application first.
  await page.goto('/');
  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await page.getByRole('link', { name: 'Aplicaciones conectadas', exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/connected-applications\/$/);
  const rows = page.getByRole('row').filter({ hasText: CLIENT_HOST });
  await expect(rows.first()).toBeVisible();
  await expect(rows.first()).toContainText(CLIENT_NAME);
  await expect(rows.first()).toContainText('No verificado');
  // The token was just used, so the row says when: the grant's last use moved with the exchange.
  await expect(rows.first()).toContainText('Último uso');
  await capture(page, '77-connected-applications-wide');

  // On a phone each application is a stack of its cells, and its Disconnect button stays on the screen (not cut at its edge).
  await page.setViewportSize(PHONE);
  await capture(page, '78-connected-applications-phone');
  expect(await scrollsSideways(page), 'Connected applications scrolls sideways on a phone').toBe(
    false,
  );
  const phoneButton = rows.first().getByRole('button', { name: 'Desconectar', exact: true });
  const box = await phoneButton.boundingBox();
  expect(box, 'the Disconnect button is on the page').not.toBeNull();
  expect(
    (box?.x ?? 0) + (box?.width ?? 0),
    'the Disconnect button ends inside the phone screen',
  ).toBeLessThanOrEqual(PHONE.width);
  await page.setViewportSize(DESKTOP);

  // Disconnect asks first. After it, the application's tokens stop working on the MCP endpoint at once.
  const before = await rows.count();
  await rows.first().getByRole('button', { name: 'Desconectar', exact: true }).click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog.getByText('¿Desconectar esta aplicación?', { exact: true })).toBeVisible();
  await dialog.getByRole('button', { name: 'Desconectar', exact: true }).click();
  await expect(page.getByText('Aplicación desconectada.', { exact: true })).toBeVisible();
  await expect(rows).toHaveCount(before - 1);
  expect(await mcpStatus(request, issued.access_token)).toBe(401);
});

test('Connect Claude gives the address and both ways to connect, and the page fits a phone', async ({
  page,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto('/settings/connect-claude/');
  await expect(page.getByText('Conectar Claude a tu cuenta', { exact: true })).toBeVisible();

  // The address is the MCP endpoint exactly as Claude must receive it; the commands name it too.
  const address = `${baseUrl()}/mcp`;
  await expect(page.locator('#connect-claude-address')).toHaveValue(address);
  await expect(
    page
      .locator('pre code')
      .filter({ hasText: `claude mcp add --transport http taskel ${address}` }),
  ).toHaveCount(1);
  await expect(page.locator('pre code').filter({ hasText: 'claude mcp login taskel' })).toHaveCount(
    1,
  );
  await expect(page.getByText('Claude Code', { exact: true })).toBeVisible();
  await expect(page.getByText('claude.ai y Claude Desktop', { exact: true })).toBeVisible();
  // The suite's server answers on a loopback address over http, so the page warns that claude.ai cannot reach it.
  await expect(page.getByText('Esta dirección no es pública', { exact: true })).toBeVisible();
  await capture(page, '75-connect-claude-wide');

  await page.setViewportSize(PHONE);
  await expect(page.getByText('claude.ai y Claude Desktop', { exact: true })).toBeVisible();
  await capture(page, '76-connect-claude-phone');
  expect(await scrollsSideways(page), 'Connect Claude scrolls sideways on a phone').toBe(false);
});

test('the page clock only words a request that has run out: Approve and Deny stay usable until the server refuses', async ({
  page,
  request,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());
  const started = await startAuthorization(page);

  // The page's own clock says when a request has run out, so the test moves that clock on, as the timer tests do. The server has its
  // own clock: the request still lives there, so the page must not refuse it (milestone M7-0A, item 7).
  await page.clock.install();
  await page.goto(started.consentUrl);
  await expect(page.getByRole('button', { name: 'Aprobar', exact: true })).toBeVisible();
  // A request lives ten minutes, and eleven pass here in one step.
  await page.clock.fastForward(11 * 60_000);
  await expect(page.getByText(EXPIRED_BY_CLOCK)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Aprobar', exact: true })).toBeEnabled();
  await expect(page.getByRole('button', { name: 'Rechazar', exact: true })).toBeEnabled();
  await expect(
    page.getByText('Si no has empezado tú esta conexión, recházala.', { exact: true }),
  ).toBeVisible();
  await capture(page, '74-consent-expired');
  await page.setViewportSize(PHONE);
  await capture(page, '80-consent-expired-phone');
  expect(await scrollsSideways(page), 'the expired request scrolls sideways on a phone').toBe(
    false,
  );
  await page.setViewportSize(DESKTOP);

  // The server refuses the request once it is decided: the same staff member denies it from this browser's context, and the
  // browser's binding cookie is sent with the call, as it is for the page.
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const denied = await page.request.post(`/api/v1/oauth/requests/${started.requestId}/deny`, {
    headers: bearer(token),
  });
  expect(denied.status()).toBe(200);

  await page.getByRole('button', { name: 'Aprobar', exact: true }).click();
  await expect(page.getByText(GONE_TITLE, { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Aprobar', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Rechazar', exact: true })).toHaveCount(0);
});

test('a request that a newer connection of the same browser replaced says so, and is not reported as not found', async ({
  page,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());
  const first = await startAuthorization(page);
  await page.goto(first.consentUrl);
  await expect(page.getByText(CONSENT_TITLE, { exact: true })).toBeVisible();

  // Claude starts a second connection in the same browser: the browser's binding cookie now belongs to the second request.
  const second = await startAuthorization(page);
  await page.goto(second.consentUrl);
  await expect(page.getByText(CONSENT_TITLE, { exact: true })).toBeVisible();

  // The first request is no longer the browser's: the server refuses it, and the page says that a newer request replaced it.
  await page.goto(first.consentUrl);
  await expect(page.getByText(REPLACED_TITLE, { exact: true })).toBeVisible();
  await expect(page.getByText(GONE_TITLE, { exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Aprobar', exact: true })).toHaveCount(0);
  await capture(page, '84-consent-replaced');
  await page.setViewportSize(PHONE);
  await capture(page, '85-consent-replaced-phone');
  expect(await scrollsSideways(page), 'the replaced request scrolls sideways on a phone').toBe(
    false,
  );
  await page.setViewportSize(DESKTOP);

  // The newest request of the browser still answers.
  await page.goto(second.consentUrl);
  await expect(page.getByText(CONSENT_TITLE, { exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Aprobar', exact: true })).toBeVisible();
});

test('Connect Claude says how long an approved application stays connected, and how long one without the permission lasts', async ({
  page,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto('/settings/connect-claude/');
  await expect(page.getByText('Conectar Claude a tu cuenta', { exact: true })).toBeVisible();
  await expect(page.getByText(LIFETIME_ES, { exact: true })).toBeVisible();
  await capture(page, '86-connect-claude-lifetime');

  await page.setViewportSize(PHONE);
  await expect(page.getByText(LIFETIME_ES, { exact: true })).toBeVisible();
  expect(await scrollsSideways(page), 'Connect Claude scrolls sideways on a phone').toBe(false);
  await page.setViewportSize(DESKTOP);
});

test('the consent page and Connect Claude read in English for an account whose language is English', async ({
  page,
  request,
}) => {
  // An account of its own, so the seeded accounts keep Spanish. The language saved on the profile applies on every device
  // (auth-provider), so the test chooses English on the profile, as a person does in the user menu.
  const suffix = uniqueSuffix();
  const email = `oauth.${suffix}@taskel.test`;
  const password = `oauth-${suffix}-password`;
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  const created = await apiCreateUser(request, adminToken, {
    email,
    name: `OAuth ${suffix}`,
    kind: 'staff',
    role: 'member',
  });
  await apiAcceptInvite(request, created.invite_url, password);
  await signIn(page, email, password);
  await page.getByRole('button', { name: 'Cuenta y preferencias', exact: true }).click();
  await page.getByRole('menuitemradio', { name: 'English', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');

  const started = await startAuthorization(page);
  await page.goto(started.consentUrl);

  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await expect(
    page.getByText('Connect this application to Taskel?', { exact: true }),
  ).toBeVisible();
  await expect(page.getByText('This computer (localhost)', { exact: true })).toBeVisible();
  await expect(
    page.getByText('Read and change projects, tasks, time and tickets, as you.', { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText('Stay connected for up to 90 days, then approve again.', { exact: true }),
  ).toBeVisible();
  await expect(page.getByRole('button', { name: 'Approve', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Deny', exact: true })).toBeVisible();
  await capture(page, '82-consent-english');

  await page.goto('/settings/connect-claude/');
  await expect(page.getByText('Connect Claude to your account', { exact: true })).toBeVisible();
  await expect(page.getByText('claude.ai and Claude Desktop', { exact: true })).toBeVisible();
  await expect(
    page.getByText(
      'An approved application stays connected for up to 90 days, then you approve it again. Without the "Stay connected" permission, the connection ends after one hour.',
      { exact: true },
    ),
  ).toBeVisible();
  await capture(page, '83-connect-claude-english');
});
