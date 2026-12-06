import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { baseUrl, seedPassword, uniqueSuffix } from './support/config';
import { bearer } from './support/api';
import { mainNavigation, signIn } from './support/ui';

// A staff member creates a personal token, copies it, and revokes it (docs/milestones/M1-identity.md, Rules and App).

test('a staff member creates a personal token, copies it once and revokes it', async ({
  page,
  context,
  request,
}) => {
  const name = `Script ${uniqueSuffix()}`;
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: baseUrl() });

  await signIn(page, SEED.member.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await page.getByRole('link', { name: 'Tokens personales', exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/tokens\/$/);

  // The lifetime is limited to 365 days: a longer one is refused on the screen and nothing is created.
  await page.getByLabel('Nombre', { exact: true }).fill(name);
  await page.getByLabel('Caduca en (días)').fill('400');
  await page.getByRole('button', { name: 'Crear token', exact: true }).click();
  await expect(page.getByText('Elige un número de días entre 1 y 365.')).toBeVisible();

  await page.getByLabel('Caduca en (días)').fill('30');
  await page.getByRole('button', { name: 'Crear token', exact: true }).click();

  // The value is shown once, in a box with a copy button.
  const shown = page.getByLabel('Copia tu token ahora', { exact: true });
  await expect(shown).toBeVisible();
  const token = await shown.inputValue();
  expect(token.startsWith('qdp_')).toBe(true);

  await page.getByRole('button', { name: 'Copiar token', exact: true }).click();
  await expect(page.getByText('Copiado al portapapeles.')).toBeVisible();
  await page.getByRole('button', { name: 'Ya lo he guardado', exact: true }).click();
  await expect(shown).toHaveCount(0);

  // The list keeps the name and the last characters of the value, never the value itself.
  const row = page.getByRole('row').filter({ hasText: name });
  await expect(row).toBeVisible();
  await expect(row).toContainText(`…${token.slice(-4)}`);
  await expect(row).not.toContainText(token);

  await row.getByRole('button', { name: 'Revocar', exact: true }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Revocar', exact: true }).click();
  await expect(page.getByText('Token revocado.')).toBeVisible();
  await expect(row).toHaveCount(0);

  // The server stops accepting the token at once.
  const answer = await request.get('/api/v1/auth/me', { headers: bearer(token) });
  expect(answer.status()).toBe(401);
});
