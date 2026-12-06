import type { TicketDetailDto } from '../src/types/api';
import { SEED } from './support/accounts';
import { apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { acmeBug } from './support/tickets';
import { expect, test } from './support/test';
import { signIn } from './support/ui';

// The staff edit of a ticket's title, description and bug fields (docs/milestones/M4-dashboard.md, Carried over from M3, item 9).

test('a staff member edits the title, the description and the bug fields of a ticket, and the change shows in its activity', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const ticket = await acmeBug(request, `The export button ${suffix}`);

  await signIn(page, SEED.member.email, seedPassword());
  await page.goto(`/tickets/view/?id=${ticket.key}`);
  await expect(
    page.getByRole('heading', { level: 1, name: `The export button ${suffix}` }),
  ).toBeVisible();

  await page.getByRole('button', { name: 'Editar ticket', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Editar ticket', exact: true });
  await expect(dialog.getByLabel('Título', { exact: true })).toHaveValue(
    `The export button ${suffix}`,
  );

  // A blank title is refused in the dialog, and the ticket keeps its own.
  await dialog.getByLabel('Título', { exact: true }).fill('   ');
  await dialog.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(
    dialog.getByText('El título tiene entre 1 y 200 caracteres.', { exact: true }),
  ).toBeVisible();
  await expect(dialog).toBeVisible();

  await dialog.getByLabel('Título', { exact: true }).fill(`The export button works ${suffix}`);
  await dialog
    .getByLabel('Descripción', { exact: true })
    .fill(`The monthly export ${suffix} now downloads a CSV file.`);
  await dialog
    .getByLabel('Pasos para reproducirlo', { exact: true })
    .fill('1. Open the monthly report.\n2. Press Export.');
  await dialog.getByLabel('Entorno', { exact: true }).fill('Firefox 140, Ubuntu 24.04');
  await dialog.getByRole('button', { name: 'Guardar', exact: true }).click();

  await expect(page.getByText('Ticket guardado.', { exact: true })).toBeVisible();
  await expect(dialog).toHaveCount(0);
  await expect(
    page.getByRole('heading', { level: 1, name: `The export button works ${suffix}` }),
  ).toBeVisible();
  await expect(
    page.getByText(`The monthly export ${suffix} now downloads a CSV file.`, { exact: false }),
  ).toBeVisible();

  // The change is in the activity panel, with the fields it changed.
  const activity = page.getByRole('region', { name: 'Actividad', exact: true });
  await expect(activity).toContainText('Ticket modificado');
  for (const field of ['Título', 'Descripción', 'Pasos para reproducirlo', 'Entorno']) {
    await expect(activity).toContainText(field);
  }

  // The server keeps the same text.
  const member = await apiSignIn(request, SEED.member.email, seedPassword());
  const saved = (await (
    await request.get(`/api/v1/tickets/${ticket.key}`, { headers: bearer(member) })
  ).json()) as TicketDetailDto;
  expect(saved.title).toBe(`The export button works ${suffix}`);
  expect(saved.environment).toBe('Firefox 140, Ubuntu 24.04');
  expect(saved.steps_to_reproduce).toBe('1. Open the monthly report.\n2. Press Export.');
});
