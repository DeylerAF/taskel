import type { APIRequestContext } from '@playwright/test';
import { apiSignIn, bearer } from './support/api';
import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { expect, test } from './support/test';
import { capture, mainNavigation, signIn } from './support/ui';

// The client portal of milestone M3 (docs/milestones/M3-tickets.md, App; the portal part is M3-D). A client user sees the
// counters and the latest tickets on the home, the list with its unread marks and filters, the form (the similar-tickets
// hint, the bug fields, files by picker, drop and paste) and the ticket view (the thread, the reply box with files, the
// close action). The seed gives Acme's user the tickets TK-1001 to TK-1004 and Globex's user TK-1005 and TK-1006.
// The tests run one after another on one database: each reads the counts it needs from the server before it changes anything.

/** A 1x1 PNG, a real image, so the browser can show it. */
const PNG_BASE64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

const NEW_TITLE = 'The contact form goes blank again';

/** The number of tickets the server counts for a list query, as the caller sees them. */
async function ticketTotal(
  request: APIRequestContext,
  token: string,
  query: string,
): Promise<number> {
  const response = await request.get(`/api/v1/tickets?${query}`, { headers: bearer(token) });
  expect(response.status(), `the list ${query}`).toBe(200);
  return ((await response.json()) as { total: number }).total;
}

test('the home counts the tickets of the client and shows the latest ones', async ({
  page,
  request,
}) => {
  // The seed: Acme's user sees three open tickets (one of them waiting for the client), no resolved one.
  const token = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
  expect(
    await ticketTotal(
      request,
      token,
      'status=new&status=triaged&status=in_progress&status=waiting_client&limit=1',
    ),
  ).toBe(3);
  expect(await ticketTotal(request, token, 'status=waiting_client&limit=1')).toBe(1);
  expect(await ticketTotal(request, token, 'status=resolved&limit=1')).toBe(0);

  await signIn(page, SEED.acmeUser.email, seedPassword());
  await expect(page.getByRole('heading', { name: `Hola, ${SEED.acmeUser.name}` })).toBeVisible();
  await expect(page.getByRole('link', { name: /^Abiertos/ })).toContainText('3');
  await expect(page.getByRole('link', { name: /^Esperando tu respuesta/ })).toContainText('1');
  await expect(page.getByRole('link', { name: /^Resueltos/ })).toContainText('0');
  await expect(page.getByRole('table')).toContainText('TK-1001');
  await capture(page, '30-portal-home');
});

test('the list shows the unread marks and filters by the groups of statuses', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await mainNavigation(page)
    .getByRole('link', { name: /^Tickets/ })
    .click();
  await expect(page).toHaveURL(/\/portal\/tickets\/$/);
  await expect(page.getByRole('heading', { name: 'Tickets', exact: true })).toBeVisible();

  const table = page.getByRole('table');
  await expect(table.getByRole('row')).toHaveCount(5);
  await expect(table.getByRole('row').filter({ hasText: 'TK-1001' })).toContainText('Sin leer');

  await page.getByRole('combobox', { name: 'Estado' }).click();
  await page.getByRole('option', { name: 'Esperando tu respuesta', exact: true }).click();
  await expect(table.getByRole('row')).toHaveCount(2);
  await expect(table).toContainText('TK-1003');
  await capture(page, '16-portal-tickets-waiting');
});

test('the form refuses an empty title and names the rule', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.getByRole('link', { name: 'Nuevo ticket', exact: true }).click();
  await expect(page).toHaveURL(/\/portal\/tickets\/new\/$/);
  await page.getByRole('button', { name: 'Enviar ticket', exact: true }).click();
  await expect(page.getByText('El título tiene entre 1 y 200 caracteres.')).toBeVisible();
  await expect(page).toHaveURL(/\/portal\/tickets\/new\/$/);
});

test('a client files a bug with a pasted screenshot, a note and a similar ticket in view', async ({
  page,
}) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.getByRole('link', { name: 'Nuevo ticket', exact: true }).click();
  await expect(page).toHaveURL(/\/portal\/tickets\/new\/$/);

  // The title suggests the seeded ticket TK-1001; the hint opens it in another tab and does not block the form.
  await page.getByLabel('Título').fill(NEW_TITLE);
  const similar = page.getByRole('region', { name: 'Tickets parecidos' });
  await expect(similar).toContainText('TK-1001');
  await expect(similar.getByRole('link', { name: 'TK-1001' })).toHaveAttribute('target', '_blank');

  await page.getByLabel('Descripción').fill('Pressing Send on the export page does nothing.');
  await page.getByLabel('Pasos para reproducirlo').fill('1. Open the export page.\n2. Press Send.');
  await page.getByLabel('Resultado esperado').fill('A file is downloaded.');
  await page.getByLabel('Resultado real').fill('Nothing happens.');
  await page.getByLabel('Entorno').fill('Chrome 130, Windows 11');

  // A screenshot pasted into the description becomes a file of the form, named by the clipboard.
  await page.locator('#ticket-description').evaluate((element, base64) => {
    const bytes = Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));
    const data = new DataTransfer();
    data.items.add(new File([bytes], 'image.png', { type: 'image/png' }));
    element.dispatchEvent(
      new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }),
    );
  }, PNG_BASE64);
  await expect(page.getByText('image.png', { exact: true })).toBeVisible();

  // A text note comes from the picker of the form.
  await page.locator('#ticket-files').setInputFiles({
    name: 'steps.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('Export page, March data.\n'),
  });
  await expect(page.getByText('steps.txt', { exact: true })).toBeVisible();

  await capture(page, '34-portal-new-ticket');
  await page.getByRole('button', { name: 'Enviar ticket', exact: true }).click();

  // The ticket exists, so the view opens with its text, its bug fields and both files.
  await expect(page).toHaveURL(/\/portal\/tickets\/view\/\?id=TK-\d+$/);
  await expect(page.getByRole('heading', { level: 1, name: NEW_TITLE })).toBeVisible();
  await expect(page.getByText('Nothing happens.')).toBeVisible();
  await expect(page.getByText('Chrome 130, Windows 11')).toBeVisible();

  const picture = page.getByRole('img', { name: 'image.png' });
  await expect(picture).toHaveAttribute('src', /^blob:/);
  await expect
    .poll(() => picture.evaluate((element: HTMLImageElement) => element.naturalWidth))
    .toBe(1);

  const download = page.waitForEvent('download');
  await page
    .getByRole('listitem')
    .filter({ hasText: 'steps.txt' })
    .getByRole('button', { name: 'Descargar', exact: true })
    .click();
  expect((await download).suggestedFilename()).toBe('steps.txt');
  await capture(page, '17-portal-ticket-view');
});

test('the thread takes a reply with a file, and the client closes the ticket', async ({ page }) => {
  await signIn(page, SEED.acmeUser.email, seedPassword());
  // TK-1003 waits for the client: a reply moves it to work in progress, and closing it ends the thread.
  await page.goto('/portal/tickets/view/?id=TK-1003');
  await expect(
    page.getByRole('heading', { level: 1, name: 'Which browsers can our staff use?' }),
  ).toBeVisible();
  await expect(page.getByText('El equipo espera tu respuesta para seguir.')).toBeVisible();

  await page.getByLabel('Tu respuesta').fill('Chrome 130 and Safari 18.');
  await page.locator('#reply-files').setInputFiles({
    name: 'versions.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('Chrome 130, Safari 18.\n'),
  });
  await expect(page.getByText('versions.txt', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Enviar respuesta', exact: true }).click();

  const reply = page.getByRole('listitem').filter({ hasText: 'Chrome 130 and Safari 18.' });
  await expect(reply).toContainText('versions.txt');
  await expect(page.getByText('El equipo espera tu respuesta para seguir.')).toHaveCount(0);
  await expect(page.getByText('En curso', { exact: true })).toBeVisible();

  // A file for the ticket itself, outside any message, is listed among the files of the ticket.
  await page.locator('#ticket-files-add').setInputFiles({
    name: 'ticket-note.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('Measured on the office laptops.\n'),
  });
  await expect(page.getByText('Archivo añadido.')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Archivos del ticket' })).toBeVisible();
  await expect(page.getByText('ticket-note.txt', { exact: true })).toBeVisible();

  await capture(page, '18-portal-ticket-thread');
  await page.getByRole('button', { name: 'Cerrar ticket', exact: true }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Cerrar ticket', exact: true })
    .click();
  await expect(page.getByText('Ticket cerrado.')).toBeVisible();
  await expect(page.getByText('Cerrado', { exact: true }).first()).toBeVisible();
  await expect(page.getByText('Este ticket está cerrado o rechazado')).toBeVisible();
  await expect(page.getByLabel('Tu respuesta')).toHaveCount(0);
  await capture(page, '35-portal-ticket-closed');
});

test('opening an unread ticket takes it off the count of the navigation', async ({
  page,
  request,
}) => {
  const token = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
  const before = await ticketTotal(request, token, 'unread=true&limit=1');
  expect(before).toBeGreaterThan(0);

  await signIn(page, SEED.acmeUser.email, seedPassword());
  const entry = mainNavigation(page).getByRole('link', { name: /^Tickets/ });
  await expect(entry).toHaveAccessibleName(new RegExp(`^Tickets ${before} sin leer$`));

  await page.goto('/portal/tickets/view/?id=TK-1004');
  await expect(
    page.getByRole('heading', { level: 1, name: 'Wrong price on the second product' }),
  ).toBeVisible();
  await expect(entry).toHaveAccessibleName(new RegExp(`^Tickets ${before - 1} sin leer$`));
});

test('a Globex user who opens an Acme ticket gets the not-found answer', async ({ page }) => {
  await signIn(page, SEED.globexUser.email, seedPassword());
  await page.goto('/portal/tickets/view/?id=TK-1001');
  // The route announcer of Next is an alert too, so the sentence itself names the message.
  await expect(
    page.getByRole('alert').filter({ hasText: 'No hay ningún ticket con ese número.' }),
  ).toBeVisible();
  await expect(page.getByRole('heading', { name: 'The contact form goes blank' })).toHaveCount(0);
});
