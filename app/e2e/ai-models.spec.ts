import type { Page } from '@playwright/test';
import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { seedPassword, uniqueSuffix } from './support/config';
import { apiCreateModelConnection, apiSignIn, bearer } from './support/api';
import { capture, mainNavigation, signIn } from './support/ui';

// Settings → Administration → AI models (docs/milestones/M6-assistant.md, "App" and "Tests"). Nothing here calls a model
// provider: a connection is only stored, its key is never answered again, and the assistant's settings are only saved.
// The connection test and the assistant's conversations come in later parts, with the stand-in of the provider.

/** The settings' section navigation, at the current width. */
const settingsSections = (page: Page) =>
  page.getByRole('navigation', { name: 'Secciones de ajustes' });

/** Everything the browser keeps for this page: its HTML and its web storage. A key must be in none of it. */
async function expectNoText(page: Page, secret: string): Promise<void> {
  expect(await page.content(), 'the HTML of the page').not.toContain(secret);
  const stored = await page.evaluate(
    () => JSON.stringify({ ...window.localStorage }) + JSON.stringify({ ...window.sessionStorage }),
  );
  expect(stored, 'the web storage of the page').not.toContain(secret);
}

test('an administrator adds a connection, sees only its last four characters, replaces the key and removes it', async ({
  page,
}) => {
  const suffix = uniqueSuffix();
  const label = `Meta de pruebas ${suffix}`;
  const key = `clave-de-prueba-${suffix}-WXYZ`;
  const replacement = `otra-clave-${suffix}-QRST`;

  await signIn(page, SEED.admin.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await settingsSections(page).getByRole('link', { name: 'Administración', exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/administration\/ai-models\/$/);
  await expect(page.getByRole('heading', { name: 'Administración', exact: true })).toBeVisible();

  // Add: the key field is a password field that starts empty and that browsers do not fill from a saved password.
  await page.getByRole('button', { name: 'Añadir conexión', exact: true }).click();
  const adding = page.getByRole('dialog');
  const keyField = adding.getByLabel('Clave de API', { exact: true });
  await expect(keyField).toHaveValue('');
  await expect(keyField).toHaveAttribute('type', 'password');
  await expect(keyField).toHaveAttribute('autocomplete', 'new-password');
  await adding.getByLabel('Nombre', { exact: true }).fill(label);
  await keyField.fill(key);

  const created = page.waitForResponse(
    (response) =>
      response.request().method() === 'POST' &&
      new URL(response.url()).pathname === '/api/v1/admin/model-connections',
  );
  await adding.getByRole('button', { name: 'Guardar conexión', exact: true }).click();
  const answer = await created;
  expect(answer.status()).toBe(201);
  // The answer of the server holds the last four characters and never the key.
  expect(await answer.text()).not.toContain(key);
  await expect(page.getByText('Conexión añadida.', { exact: true })).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);

  const row = page.getByRole('row').filter({ hasText: label });
  await expect(row).toContainText('••••••••WXYZ');
  await expect(row).toContainText('Meta Model API');
  await expect(row).not.toContainText(key);
  await expectNoText(page, key);
  await capture(page, '47-admin-ai-models');

  // Replace: the new key field starts empty too, and the old one is gone from the screen at once.
  await row.getByRole('button', { name: 'Cambiar clave', exact: true }).click();
  const replacing = page.getByRole('dialog');
  await expect(replacing.getByLabel('Clave de API', { exact: true })).toHaveValue('');
  await replacing.getByLabel('Clave de API', { exact: true }).fill(replacement);
  const replaced = page.waitForResponse(
    (response) =>
      response.request().method() === 'PATCH' &&
      new URL(response.url()).pathname.startsWith('/api/v1/admin/model-connections/'),
  );
  await replacing.getByRole('button', { name: 'Guardar clave', exact: true }).click();
  expect((await replaced).status()).toBe(200);
  await expect(page.getByText('Clave cambiada.', { exact: true })).toBeVisible();
  await expect(row).toContainText('••••••••QRST');
  await expect(row).not.toContainText('WXYZ');
  await expectNoText(page, key);
  await expectNoText(page, replacement);

  // Remove: the question comes first, and the row goes once the server has removed the connection.
  await row.getByRole('button', { name: 'Quitar', exact: true }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Quitar', exact: true }).click();
  await expect(page.getByText('Conexión quitada.', { exact: true })).toBeVisible();
  await expect(row).toHaveCount(0);

  // The activity log names the three changes, and never holds a key.
  await mainNavigation(page).getByRole('link', { name: 'Actividad', exact: true }).click();
  await expect(page).toHaveURL(/\/activity\/$/);
  await expect(page.getByText('Conexión de modelo quitada').first()).toBeVisible();
  await expect(page.getByText('Conexión de modelo añadida').first()).toBeVisible();
  await expectNoText(page, key);
  await expectNoText(page, replacement);
});

test('a member finds no administration entry, and the page is forbidden to them', async ({
  page,
  request,
}) => {
  await signIn(page, SEED.member.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await expect(
    settingsSections(page).getByRole('link', { name: 'Tokens personales' }),
  ).toBeVisible();
  await expect(settingsSections(page).getByRole('link', { name: 'Administración' })).toHaveCount(0);

  // A direct visit shows the forbidden state, and the address stays as it is.
  await page.goto('/settings/administration/ai-models/');
  await expect(page.getByText('Acceso no permitido', { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/settings\/administration\/ai-models\/$/);
  await expect(page.getByRole('button', { name: 'Añadir conexión', exact: true })).toHaveCount(0);
  await capture(page, '48-member-administration-forbidden');

  // The server agrees: the connections and the assistant's settings answer `forbidden` to a member.
  const token = await apiSignIn(request, SEED.member.email, seedPassword());
  const connections = await request.get('/api/v1/admin/model-connections', {
    headers: bearer(token),
  });
  expect(connections.status()).toBe(403);
  const assistant = await request.get('/api/v1/admin/assistant', { headers: bearer(token) });
  expect(assistant.status()).toBe(403);
});

test('a client administrator has no administration entry either', async ({ page }) => {
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/profile\/$/);
  await expect(settingsSections(page).getByRole('link', { name: 'Administración' })).toHaveCount(0);

  await page.goto('/settings/administration/');
  await expect(page.getByText('Acceso no permitido', { exact: true })).toBeVisible();
});

test('an administrator saves the assistant settings: the training switch guards the contributor model', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const label = `Meta asistente ${suffix}`;
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  await apiCreateModelConnection(request, token, {
    label,
    provider: 'meta',
    api_key: `clave-asistente-${suffix}-1234`,
  });

  await signIn(page, SEED.admin.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await settingsSections(page).getByRole('link', { name: 'Administración', exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/administration\/ai-models\/$/);

  // Nothing is chosen yet: the assistant is off, and the status says why.
  await expect(
    page.getByText('El asistente está desactivado: no hay ninguna conexión elegida.', {
      exact: true,
    }),
  ).toBeVisible();
  await expect(page.getByText('Límites del servidor', { exact: true })).toBeVisible();

  // A contributor model needs the training switch: without it nothing is saved, and the form says so.
  await page.getByRole('combobox', { name: 'Conexión', exact: true }).click();
  await page.getByRole('option', { name: `${label} · Meta Model API` }).click();
  await page.getByLabel('Modelo', { exact: true }).fill('muse-spark-1.3-contributor');
  await page.getByRole('button', { name: 'Guardar asistente', exact: true }).click();
  await expect(
    page.getByText(
      'Este modelo entrena con el contenido. Activa su interruptor o elige otro modelo.',
      { exact: true },
    ),
  ).toBeVisible();
  await expect(
    page.getByText('El asistente está desactivado: no hay ninguna conexión elegida.', {
      exact: true,
    }),
  ).toBeVisible();

  // With the switch on, the model is saved and the assistant is on.
  await page
    .getByRole('switch', { name: 'Permitir modelos que entrenan con el contenido' })
    .click();
  await expect(page.getByRole('note')).toContainText('entrenar');
  await page.getByRole('button', { name: 'Guardar asistente', exact: true }).click();
  await expect(page.getByText('Asistente guardado.', { exact: true })).toBeVisible();
  await expect(page.getByText('El asistente está activo.', { exact: true })).toBeVisible();

  // The saved values come back after a reload, and the connection the assistant uses cannot be removed.
  await page.reload();
  await expect(page.getByRole('combobox', { name: 'Conexión', exact: true })).toContainText(label);
  await expect(page.getByLabel('Modelo', { exact: true })).toHaveValue(
    'muse-spark-1.3-contributor',
  );
  await expect(
    page.getByRole('switch', { name: 'Permitir modelos que entrenan con el contenido' }),
  ).toBeChecked();
  const row = page.getByRole('row').filter({ hasText: label });
  await expect(row.getByText('La usa el asistente', { exact: true })).toBeVisible();
  await expect(row.getByRole('button', { name: 'Quitar', exact: true })).toBeDisabled();

  // Meta takes no effort `max`, and the suggestion of the contributor model says that it trains on the content.
  await page.getByRole('combobox', { name: 'Esfuerzo', exact: true }).click();
  await expect(page.getByRole('option', { name: 'Muy alto', exact: true })).toBeVisible();
  await expect(page.getByRole('option', { name: 'Máximo', exact: true })).toHaveCount(0);
  await page.keyboard.press('Escape');
  const contributor = page.getByRole('button', { name: /^muse-spark-1\.3-contributor/ });
  await expect(contributor).toContainText('Entrena con el contenido');
  await capture(page, '49-admin-assistant');

  // Switching the assistant off frees the connection, which can then be removed.
  await page.getByRole('combobox', { name: 'Conexión', exact: true }).click();
  await page.getByRole('option', { name: 'Ninguna: el asistente está desactivado' }).click();
  await page.getByLabel('Modelo', { exact: true }).fill('');
  await page.getByRole('button', { name: 'Guardar asistente', exact: true }).click();
  await expect(page.getByText('Asistente guardado.', { exact: true })).toBeVisible();
  await expect(
    page.getByText('El asistente está desactivado: no hay ninguna conexión elegida.', {
      exact: true,
    }),
  ).toBeVisible();
  await expect(row.getByText('La usa el asistente', { exact: true })).toHaveCount(0);
  await row.getByRole('button', { name: 'Quitar', exact: true }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Quitar', exact: true }).click();
  await expect(page.getByText('Conexión quitada.', { exact: true })).toBeVisible();
  await expect(row).toHaveCount(0);
});
