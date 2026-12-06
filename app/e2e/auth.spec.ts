import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { baseUrl, seedPassword, uniqueSuffix } from './support/config';
import { mainNavigation, signIn, signOut, submitSignIn } from './support/ui';

// Sign-in, the home of each role, and the answers that end a session (docs/milestones/M1-identity.md, Rules and App).

const WRONG_ANSWER = 'El correo o la contraseña no son correctos.';

// Each of the four roles lands in its home and sees exactly the navigation of its role.
const ROLES = [
  {
    role: 'administrator',
    account: SEED.admin,
    home: /\/dashboard\/$/,
    roleName: 'Administración',
    links: [
      'Inicio',
      'Mis tareas',
      'Proyectos',
      // The Tickets entry carries the unread count, so its text is matched as a pattern.
      /^Tickets/,
      'Tiempo',
      'Actividad',
      'Clientes',
      'Usuarios',
      'Ajustes',
    ],
  },
  {
    role: 'member',
    account: SEED.member,
    home: /\/dashboard\/$/,
    roleName: 'Equipo',
    links: [
      'Inicio',
      'Mis tareas',
      'Proyectos',
      // The Tickets entry carries the unread count, so its text is matched as a pattern.
      /^Tickets/,
      'Tiempo',
      'Actividad',
      'Clientes',
      'Usuarios',
      'Ajustes',
    ],
  },
  {
    role: 'client administrator',
    account: SEED.acmeAdmin,
    home: /\/portal\/$/,
    roleName: 'Administrador del cliente',
    // The Tickets entry carries the unread count, so its text is matched as a pattern.
    links: ['Inicio', /^Tickets/, 'Usuarios', 'Ajustes'],
  },
  {
    role: 'client user',
    account: SEED.acmeUser,
    home: /\/portal\/$/,
    roleName: 'Usuario del cliente',
    links: ['Inicio', /^Tickets/, 'Ajustes'],
  },
];

for (const item of ROLES) {
  test(`the ${item.role} signs in and lands in the home of the role`, async ({ page }) => {
    await signIn(page, item.account.email, seedPassword());

    await expect(page).toHaveURL(item.home);
    await expect(page.getByRole('heading', { name: `Hola, ${item.account.name}` })).toBeVisible();
    await expect(page.getByText(`Has entrado como ${item.roleName}.`)).toBeVisible();
    await expect(mainNavigation(page).getByRole('link')).toHaveText(item.links);
  });
}

test('a wrong password and an unknown address get the same answer', async ({ page }) => {
  const suffix = uniqueSuffix();

  // One failed attempt per address: the seeded accounts keep their attempts for the other tests.
  await page.goto('/login/');
  const wrongPassword = await submitSignIn(page, SEED.member.email, 'wrong-password-value');
  expect(wrongPassword.status()).toBe(401);
  await expect(page.getByText(WRONG_ANSWER)).toBeVisible();

  const unknownAddress = await submitSignIn(
    page,
    `nobody.${suffix}@taskel.test`,
    'wrong-password-value',
  );
  expect(unknownAddress.status()).toBe(401);
  await expect(page.getByText(WRONG_ANSWER)).toBeVisible();
});

test('five failed attempts lock an address for a while', async ({ page }) => {
  const email = `limit.${uniqueSuffix()}@taskel.test`;

  await page.goto('/login/');
  for (let attempt = 1; attempt <= 5; attempt += 1) {
    const answer = await submitSignIn(page, email, 'wrong-password-value');
    expect(answer.status(), `attempt ${attempt}`).toBe(401);
  }

  const refused = await submitSignIn(page, email, 'wrong-password-value');
  expect(refused.status()).toBe(429);
  await expect(
    page.getByText(/Demasiados intentos fallidos\. Vuelve a intentarlo en \d+ min\./),
  ).toBeVisible();
});

test('signing out ends the session', async ({ page }) => {
  await signIn(page, SEED.admin.email, seedPassword());
  await expect(page).toHaveURL(/\/dashboard\/$/);

  await signOut(page);

  await page.goto('/dashboard/');
  await expect(page).toHaveURL(/\/login\/$/);
});

test('a visitor without a session is sent to the sign-in page', async ({ page }) => {
  await page.goto('/clients/');
  await expect(page).toHaveURL(/\/login\/$/);

  await page.goto('/');
  await expect(page).toHaveURL(/\/login\/$/);
});

// The `next` address of the sign-in page (docs/milestones/M5-oauth.md, App; milestone M7-0A, item 10): after a sign-in the page opens
// only a path of this app. Any other address ends on the home of the person's kind, and the browser never asks another site for a
// page. The unit test (lib/auth/return-path.test.ts) holds the rules; these tests hold the browser.

/** The requests to another site: the test refuses them and keeps their addresses. */
const OTHER_SITE = /^https?:\/\/evil\.example(?:[/?#]|$)/;

/** Return addresses that are not paths of this app, written the ways a visitor can write them. */
const REFUSED_RETURNS = [
  'https://evil.example/dashboard/',
  '//evil.example/dashboard/',
  '/\\evil.example/dashboard/',
  '/.//evil.example/dashboard/',
  '/\t/evil.example/dashboard/',
  'evil.example/dashboard/',
  'javascript:alert(1)',
];

test('a sign-in return that is not a path of the app never takes the person to another site', async ({
  browser,
  cspWatch,
}) => {
  // Each return gets a browser context of its own, so every sign-in starts without a session.
  for (const next of REFUSED_RETURNS) {
    const context = await browser.newContext({ baseURL: baseUrl() });
    await cspWatch.watch(context);
    const elsewhere: string[] = [];
    await context.route(OTHER_SITE, (route) => {
      elsewhere.push(route.request().url());
      return route.abort();
    });
    try {
      const visitor = await context.newPage();
      const label = `the return ${JSON.stringify(next)}`;
      await visitor.goto(`/login/?next=${encodeURIComponent(next)}`);
      const answer = await submitSignIn(visitor, SEED.admin.email, seedPassword());
      expect(answer.status(), label).toBe(200);
      await expect(visitor, label).toHaveURL(/\/dashboard\/$/);
      await expect(
        visitor.getByRole('heading', { name: `Hola, ${SEED.admin.name}` }),
        label,
      ).toBeVisible();

      // A visitor who is signed in and opens the same sign-in address is sent on in the same way.
      await visitor.goto(`/login/?next=${encodeURIComponent(next)}`);
      await expect(visitor, `signed in, ${label}`).toHaveURL(/\/dashboard\/$/);
      expect(elsewhere, `${label} asked another site for a page`).toEqual([]);
    } finally {
      await context.close();
    }
  }
});

test('a sign-in return that is a path of the app is opened after the sign-in', async ({
  browser,
  cspWatch,
}) => {
  const context = await browser.newContext({ baseURL: baseUrl() });
  await cspWatch.watch(context);
  try {
    const visitor = await context.newPage();
    await visitor.goto(`/login/?next=${encodeURIComponent('/projects/')}`);
    const answer = await submitSignIn(visitor, SEED.admin.email, seedPassword());
    expect(answer.status()).toBe(200);
    await expect(visitor).toHaveURL(/\/projects\/$/);
  } finally {
    await context.close();
  }
});
