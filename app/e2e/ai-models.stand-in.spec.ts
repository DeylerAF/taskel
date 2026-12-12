import type { Page } from '@playwright/test';
import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { seedPassword, standInUrl, uniqueSuffix } from './support/config';
import { apiSignIn } from './support/api';
import {
  apiAssistantOff,
  apiFindConnection,
  apiRemoveConnection,
  apiSetConnectionAddress,
  apiStandInConnection,
  expectNoSecretOnPage,
} from './support/assistant';
import { capture, mainNavigation, signIn } from './support/ui';

// Settings → Administration → AI models, against the stand-in of the providers (docs/milestones/M6-assistant.md, M6-C). The
// suite of `ai-models.spec.ts` stores connections and never tests them; this file tests them. Each test switches the assistant
// off again at its end, so the flows of the ticket chat and the portal see the plain form.

/** The settings' section navigation, at the current width. */
const settingsSections = (page: Page) =>
  page.getByRole('navigation', { name: 'Secciones de ajustes' });

/** Opens the AI models section as an administrator does, through the settings. */
async function openAiModels(page: Page): Promise<void> {
  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await settingsSections(page).getByRole('link', { name: 'Administración', exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/administration\/ai-models\/$/);
}

test('an administrator adds a connection, tests it against the provider list, picks a model and saves', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const label = `Anthropic de pruebas ${suffix}`;
  const key = `clave-de-prueba-${suffix}-STAND`;
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  try {
    await signIn(page, SEED.admin.email, seedPassword());
    await openAiModels(page);

    // Add: the provider is chosen from the list, the key goes into the password field.
    await page.getByRole('button', { name: 'Añadir conexión', exact: true }).click();
    const adding = page.getByRole('dialog');
    await adding.getByRole('combobox', { name: 'Proveedor', exact: true }).click();
    await page.getByRole('option', { name: 'Anthropic API', exact: true }).click();
    await adding.getByLabel('Nombre', { exact: true }).fill(label);
    await adding.getByLabel('Clave de API', { exact: true }).fill(key);
    await capture(page, '51-admin-add-connection');
    const created = page.waitForResponse(
      (response) =>
        response.request().method() === 'POST' &&
        new URL(response.url()).pathname === '/api/v1/admin/model-connections',
    );
    await adding.getByRole('button', { name: 'Guardar conexión', exact: true }).click();
    expect((await created).status()).toBe(201);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expectNoSecretOnPage(page, key);

    // The panel sets no address. The operator's switch allows one, and the gates set the stand-in's through the API.
    const connection = await apiFindConnection(request, admin, label);
    await apiSetConnectionAddress(request, admin, connection.id, standInUrl());
    await page.reload();
    const row = page.getByRole('row').filter({ hasText: label });
    await expect(row).toContainText(`Dirección propia: ${standInUrl()}`);
    await expect(row).toContainText('Sin probar');

    // Test: one request to the provider's list. The answer is the classification and the models; the row keeps the result.
    await row.getByRole('button', { name: 'Probar', exact: true }).click();
    await expect(
      page.getByText('Clave aceptada: 7 modelos disponibles.', { exact: true }),
    ).toBeVisible();
    await expect(row).toContainText('Clave aceptada');
    await expect(row).not.toContainText('Sin probar');

    // The assistant takes that connection: its suggestions are the models that the test listed, and one of them is picked.
    await page.getByRole('combobox', { name: 'Conexión', exact: true }).click();
    await page.getByRole('option', { name: `${label} · Anthropic API` }).click();
    const suggestions = page.getByRole('group', { name: 'Sugerencias de modelo' });
    await expect(suggestions.getByRole('button', { name: 'claude-fable-5-2' })).toBeVisible();
    await expect(
      page.getByText('Modelos que ofrece la última prueba de esta conexión.', { exact: true }),
    ).toBeVisible();
    await suggestions.getByRole('button', { name: 'claude-haiku-5-5' }).click();
    await page.getByRole('combobox', { name: 'Esfuerzo', exact: true }).click();
    await page.getByRole('option', { name: 'Alto', exact: true }).click();
    await page.getByRole('button', { name: 'Guardar asistente', exact: true }).click();
    await expect(page.getByText('Asistente guardado.', { exact: true })).toBeVisible();
    await expect(page.getByText('El asistente está activo.', { exact: true })).toBeVisible();
    await expect(page.getByLabel('Modelo', { exact: true })).toHaveValue('claude-haiku-5-5');
    await expect(row.getByText('La usa el asistente', { exact: true })).toBeVisible();
    await capture(page, '50-admin-ai-models-tested');

    // The key is shown nowhere, not after the test and not after the save.
    await expectNoSecretOnPage(page, key);
  } finally {
    await apiAssistantOff(request, admin);
  }
});

test('a key the provider refuses is reported by the test, and the connection stays', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const label = `Meta rechazada ${suffix}`;
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const connection = await apiStandInConnection(
    request,
    admin,
    'meta',
    label,
    `invalid-key-${suffix}`,
  );
  try {
    await signIn(page, SEED.admin.email, seedPassword());
    await openAiModels(page);
    const row = page.getByRole('row').filter({ hasText: label });
    await row.getByRole('button', { name: 'Probar', exact: true }).click();
    await expect(row).toContainText('Clave rechazada');
    await expect(
      page.getByRole('row').filter({ hasText: label }).getByText('Clave rechazada'),
    ).toBeVisible();
    // A refused key lists no models, so the assistant offers the provider's suggestions, not a list.
    await page.getByRole('combobox', { name: 'Conexión', exact: true }).click();
    await page.getByRole('option', { name: `${label} · Meta Model API` }).click();
    await expect(
      page.getByText('Modelos que ofrece la última prueba de esta conexión.', { exact: true }),
    ).toHaveCount(0);
    await expect(
      page.getByRole('group', { name: 'Sugerencias de modelo' }).getByRole('button', {
        name: 'muse-ember-1.0',
      }),
    ).toBeVisible();
    await page.keyboard.press('Escape');
  } finally {
    await apiRemoveConnection(request, admin, connection.id);
  }
});

test('a Gemini connection lists its free-tier models, every one marked as training, and takes low, medium or high', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const label = `Gemini de pruebas ${suffix}`;
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const connection = await apiStandInConnection(
    request,
    admin,
    'gemini',
    label,
    `clave-gemini-${suffix}-GEMI`,
  );
  try {
    await signIn(page, SEED.admin.email, seedPassword());
    await openAiModels(page);
    const row = page.getByRole('row').filter({ hasText: label });
    await expect(row).toContainText('Google Gemini API');
    await expect(row).toContainText('••••••••GEMI');

    // The test reads the model list of Google's OpenAI-compatible API (the stand-in answers the four free-tier models).
    await row.getByRole('button', { name: 'Probar', exact: true }).click();
    await expect(
      page.getByText('Clave aceptada: 4 modelos disponibles.', { exact: true }),
    ).toBeVisible();

    await page.getByRole('combobox', { name: 'Conexión', exact: true }).click();
    await page.getByRole('option', { name: `${label} · Google Gemini API` }).click();
    const suggestions = page.getByRole('group', { name: 'Sugerencias de modelo' });
    const flash = suggestions.getByRole('button', { name: /^gemini-3\.8-flash/ });
    await expect(flash).toContainText('Entrena con el contenido');
    await expect(
      suggestions.getByRole('button', { name: /^gemini-3\.1-flash-lite/ }),
    ).toContainText('Entrena con el contenido');

    // Gemini's reasoning_effort takes low, medium and high only.
    await page.getByRole('combobox', { name: 'Esfuerzo', exact: true }).click();
    await expect(page.getByRole('option', { name: 'Alto', exact: true })).toBeVisible();
    await expect(page.getByRole('option', { name: 'Muy alto', exact: true })).toHaveCount(0);
    await expect(page.getByRole('option', { name: 'Máximo', exact: true })).toHaveCount(0);
    await page.getByRole('option', { name: 'Alto', exact: true }).click();

    // The free tier trains on the content: without the switch nothing is saved.
    await flash.click();
    await expect(page.getByLabel('Modelo', { exact: true })).toHaveValue('gemini-3.8-flash');
    await page.getByRole('button', { name: 'Guardar asistente', exact: true }).click();
    await expect(
      page.getByText(
        'Este modelo entrena con el contenido. Activa su interruptor o elige otro modelo.',
        { exact: true },
      ),
    ).toBeVisible();

    await page
      .getByRole('switch', { name: 'Permitir modelos que entrenan con el contenido' })
      .click();
    await expect(page.getByRole('note')).toContainText('entrenar');
    await expect(page.getByText(/todos los modelos de Gemini \(su nivel gratuito\)/)).toBeVisible();
    await page.getByRole('button', { name: 'Guardar asistente', exact: true }).click();
    await expect(page.getByText('Asistente guardado.', { exact: true })).toBeVisible();
    await expect(page.getByText('El asistente está activo.', { exact: true })).toBeVisible();
    await expect(row.getByText('La usa el asistente', { exact: true })).toBeVisible();
  } finally {
    await apiAssistantOff(request, admin);
    await apiRemoveConnection(request, admin, connection.id);
  }
});
