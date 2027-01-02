import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiCreateUser, apiFindUser, apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { randomProjectKey } from './support/work';
import { mainNavigation, signIn } from './support/ui';

// The edit dialog of a project opened from the list (docs/milestones/M2-work-and-mcp.md, App). A list row cuts the
// description to 500 characters, so the dialog must read the whole project: a note added at its end keeps all of the
// text that was there before, instead of replacing it with the cut text.

test('the edit dialog of a long description holds the whole text and keeps it on save', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const key = randomProjectKey();
  const name = `Proyecto largo ${suffix}`;
  const description = `${'Texto de prueba. '.repeat(120)}Fin ${suffix}.`;
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const created = await request.post('/api/v1/projects', {
    data: { key, name, description },
    headers: bearer(token),
  });
  expect(created.status(), 'create the project').toBe(201);

  await signIn(page, SEED.admin.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Proyectos', exact: true }).click();
  await page.getByLabel('Buscar', { exact: true }).fill(name);
  await expect(page.getByRole('link', { name, exact: true })).toBeVisible();

  await page.getByRole('button', { name: `Más acciones de ${name}`, exact: true }).click();
  await page.getByRole('menuitem', { name: 'Editar', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Editar proyecto', exact: true });
  await expect(dialog).toBeVisible();

  // The whole description is in the form, not the first 500 characters of the list row.
  const text = dialog.getByLabel('Descripción', { exact: true });
  await expect(text).toHaveValue(description);
  await text.press('Control+End');
  await text.pressSequentially(' Nota añadida.');
  await dialog.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(dialog).toHaveCount(0);

  const read = await request.get(`/api/v1/projects/${key}`, { headers: bearer(token) });
  expect(((await read.json()) as { description: string }).description).toBe(
    `${description} Nota añadida.`,
  );
});

test('a person is put in charge of a project from its page', async ({ page, request }) => {
  const key = randomProjectKey();
  const token = await apiSignIn(request, SEED.admin.email, seedPassword());
  const created = await request.post('/api/v1/projects', {
    data: { key, name: `Proyecto con encargado ${uniqueSuffix()}` },
    headers: bearer(token),
  });
  expect(created.status(), 'create the project').toBe(201);
  const person = SEED.member;
  // Somebody who sees Acme alone, so not this project.
  const acme = await apiFindUser(request, token, SEED.acmeUser.email);
  const outsider = `Externo ${uniqueSuffix()}`;
  await apiCreateUser(request, token, {
    email: `externo-${uniqueSuffix()}@taskel.test`,
    name: outsider,
    kind: 'staff',
    role: 'member',
    client_id: null,
    scope: { all: false, clients: [acme.client_id!] },
  });

  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto(`/projects/view/?key=${key}`);
  await expect(page.getByText('Persona encargada: Nadie', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Editar proyecto', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Editar proyecto', exact: true });
  await dialog.getByLabel('Persona encargada', { exact: true }).click();
  await page.getByRole('option', { name: outsider, exact: true }).click();
  await dialog.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(page.getByText(/^Esa persona no puede llevar este trabajo/)).toBeVisible();
  await dialog.getByLabel('Persona encargada', { exact: true }).click();
  await page.getByRole('option', { name: person.name, exact: true }).click();
  await dialog.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByText(`Persona encargada: ${person.name}`, { exact: true })).toBeVisible();
});
