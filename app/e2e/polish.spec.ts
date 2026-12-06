import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiCreateUser, apiSignIn } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { mainNavigation, signIn } from './support/ui';

// The interface items carried over from milestone M1 into M2-D (docs/milestones/M2-work-and-mcp.md, "Carried over from
// M1"): each one has its check here.

test('body text uses a sans-serif face, and monospace is kept for keys and code', async ({
  page,
}) => {
  await page.goto('/login/');
  await expect(page.getByText('Iniciar sesión', { exact: true })).toBeVisible();

  // Measured in the browser with the body's own font: a monospace face gives every character the same width.
  const measured = await page.evaluate(() => {
    const context = document.createElement('canvas').getContext('2d');
    if (!context) {
      throw new Error('no canvas context');
    }
    context.font = `16px ${getComputedStyle(document.body).fontFamily}`;
    return {
      applied: context.font,
      narrow: context.measureText('iiiiiiiiiiiiiiiiiiiiiiii').width,
      wide: context.measureText('WWWWWWWWWWWWWWWWWWWWWWWW').width,
    };
  });
  // A rejected font value would leave the canvas on its default face: the check would then pass for the wrong reason.
  expect(measured.applied.startsWith('16px')).toBe(true);
  expect(measured.narrow, 'the body font is proportional').toBeLessThan(measured.wide * 0.8);
});

test('the sign-in page shows the server status only when the server is unreachable or degraded', async ({
  page,
}) => {
  // Degraded: the database is down (the server answers 503 with db false).
  await page.route('**/healthz', (route) =>
    route.fulfill({
      status: 503,
      contentType: 'application/json',
      body: JSON.stringify({ status: 'degraded', version: '0.1.0', db: false }),
    }),
  );
  await page.goto('/login/');
  await expect(page.getByText('Estado del servidor', { exact: true })).toBeVisible();
  await page.unroute('**/healthz');

  // Unreachable: the request never gets an answer.
  await page.route('**/healthz', (route) => route.abort());
  await page.goto('/login/');
  await expect(page.getByText('Estado del servidor', { exact: true })).toBeVisible();
  await expect(page.getByText('Servidor no disponible', { exact: true })).toBeVisible();
});

test('a table row stays one line high, and a long address is cut short with its full value in a tooltip', async ({
  page,
  request,
}) => {
  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  const suffix = uniqueSuffix();
  const longEmail = `long.address.${suffix}.with.a.very.long.part@taskel.test`;
  await apiCreateUser(request, adminToken, {
    email: longEmail,
    name: `Correo largo ${suffix}`,
    kind: 'staff',
    role: 'member',
  });

  await signIn(page, SEED.admin.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();

  const row = page.getByRole('row').filter({ hasText: longEmail });
  await expect(row).toBeVisible();
  // The address is one element whose tooltip (title) is the full value, and it is cut short on the screen.
  const address = row.locator(`[title="${longEmail}"]`);
  await expect(address).toHaveText(longEmail);
  expect(await address.evaluate((element) => element.scrollWidth > element.clientWidth)).toBe(true);
  // One line of text plus the cell padding: two lines of a name and an address would be well above this.
  const height = await row.evaluate((element) => element.getBoundingClientRect().height);
  expect(height).toBeLessThan(60);
});
