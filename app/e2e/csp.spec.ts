import fs from 'node:fs';
import path from 'node:path';
import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { expect, test } from './support/test';
import { mainNavigation, signIn } from './support/ui';

// The Content-Security-Policy of the web app (docs/SPEC.md section 3; docs/milestones/M2-work-and-mcp.md, "Carried over
// from M1"). The policy goes on the web app's own answers and never on the API. The browser watch of support/test.ts checks
// every test of the suite for violations; this file checks the text of the policy, the hashes of the export and the
// browser flows, and proves that the watch sees a violation when the policy blocks one.

/** The web export that the e2e server serves: scripts/e2e.sh sets TASKEL_STATIC_DIR to app/out. */
const EXPORT_DIR = path.resolve(__dirname, '..', 'out');

/** The directives of a policy and their sources, in the order the policy gives them. */
function parsePolicy(text: string): Map<string, string[]> {
  const directives = new Map<string, string[]>();
  for (const part of text.split(';')) {
    const [name, ...sources] = part.trim().split(/\s+/);
    if (name) {
      directives.set(name, sources);
    }
  }
  return directives;
}

/** The hashes of the export's hash file, one `sha256-…` per line (app/scripts/csp-hashes.mjs wrote them). */
function exportHashes(): string[] {
  const text = fs.readFileSync(path.join(EXPORT_DIR, 'csp-hashes.txt'), 'utf8');
  return text.split('\n').filter((line) => line !== '');
}

test('the web app sends the policy with the hashes of its export, on its pages and on the 404 page', async ({
  request,
}) => {
  const hashes = exportHashes();
  expect(hashes.length, 'the export has inline scripts, so it has hashes').toBeGreaterThan(0);

  for (const [url, status] of [
    ['/', 200],
    ['/login/', 200],
    ['/nope/', 404],
  ] as const) {
    const response = await request.get(url);
    expect(response.status(), url).toBe(status);

    const header = response.headers()['content-security-policy'];
    expect(header, `the policy on ${url}`).toBeDefined();
    const directives = parsePolicy(header);
    expect(directives.get('default-src'), url).toEqual(["'self'"]);
    expect(directives.get('script-src'), url).toEqual(["'self'", ...hashes.map((h) => `'${h}'`)]);
    // Styles: inline ones are allowed, scripts are not (decisions of M2-0b in the milestone file).
    expect(directives.get('style-src'), url).toEqual(["'self'", "'unsafe-inline'"]);
    expect(directives.get('connect-src'), url).toEqual(["'self'"]);
    expect(directives.get('img-src'), url).toEqual(["'self'", 'data:', 'blob:']);
    expect(directives.get('frame-ancestors'), url).toEqual(["'none'"]);
    expect(directives.get('base-uri'), url).toEqual(["'self'"]);
    expect(directives.get('form-action'), url).toEqual(["'self'"]);
  }
});

test('the API and the health check never carry the policy', async ({ request }) => {
  for (const url of ['/healthz', '/api/v1/meta', '/api/v1/nope']) {
    const response = await request.get(url);
    expect(response.headers()['content-security-policy'], url).toBeUndefined();
  }
});

test('the main flows of a signed-in administrator run without a policy violation', async ({
  page,
  cspWatch,
}) => {
  await signIn(page, SEED.admin.email, seedPassword());
  await expect(page.getByRole('heading', { name: `Hola, ${SEED.admin.name}` })).toBeVisible();

  // A dialog: the component library writes styles while it opens, and the policy must allow them.
  await mainNavigation(page).getByRole('link', { name: 'Clientes', exact: true }).click();
  await page.getByRole('button', { name: 'Nuevo cliente', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Nuevo cliente' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toBeHidden();

  await mainNavigation(page).getByRole('link', { name: 'Usuarios', exact: true }).click();
  await expect(page.getByRole('table')).toBeVisible();

  // The user menu opens and closes. Its language choice is not clicked: it would change the seeded administrator's profile,
  // which the other tests sign in with (support/accounts.ts).
  await page.getByRole('button', { name: 'Cuenta y preferencias' }).click();
  await expect(page.getByRole('menuitemradio', { name: 'English', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toBeHidden();

  expect(cspWatch.violations()).toEqual([]);
});

test('the watch reports a script that the policy blocks', async ({ page, cspWatch }) => {
  await page.goto('/login/');
  await page.evaluate(() => {
    const script = document.createElement('script');
    script.textContent = 'window.__qdProbe = true;';
    document.head.append(script);
  });

  await expect.poll(() => cspWatch.violations().length).toBeGreaterThan(0);
  expect(cspWatch.violations().join('\n')).toContain('script-src');

  // The violation is what this test expects, so it must not fail the browser check of the suite.
  cspWatch.reset();
});
