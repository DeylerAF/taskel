import type { Locator, Page } from '@playwright/test';
import type {
  ClientTicketDetailDto,
  ClientTicketList,
  TicketDetailDto,
  TicketMessageDto,
} from '../src/types/api';
import { SEED } from './support/accounts';
import { apiCreateToken, apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { expect, test } from './support/test';
import { capture, mainNavigation, signIn, signOut } from './support/ui';

// The end-to-end flows of milestone M3 (docs/milestones/M3-tickets.md, Tests, and M3-F). A client of Acme files a bug with a
// pasted screenshot; staff see it unread in the inbox, answer it, keep an internal note and make a task from it; the client
// sees the answer and not the note, replies and closes. A Globex user gets the not-found answer for that ticket in the app,
// in the API and through the file links. A draft that a script writes through the API stays a draft until staff send it.
// The first two tests follow one ticket, so they run as a serial group; the third one uses a ticket of the seed.

/** A 1x1 PNG, a real image, so the browser can show it. */
const PNG_BASE64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

/**
 * The Acme ticket of the seed that is triaged and has an internal note (TK-1002). The seed numbers the tickets in order, and no
 * other test writes to it, so the third flow can use it.
 */
const SEEDED_TICKET = 'TK-1002';
const SEEDED_TICKET_TITLE = 'A dark theme for the portal';

/** The error envelope of the API (docs/SPEC.md section 3). */
type ApiErrorBody = { error: { code: string } };

/** Pastes an image into an element, the way a copied screenshot is pasted into a text box. */
function pasteImage(element: Locator): Promise<void> {
  return element.evaluate((node, base64) => {
    const bytes = Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));
    const data = new DataTransfer();
    data.items.add(new File([bytes], 'image.png', { type: 'image/png' }));
    node.dispatchEvent(
      new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }),
    );
  }, PNG_BASE64);
}

/** The key of the ticket that the page shows, read from its address (`/portal/tickets/view/?id=TK-1009`). */
function ticketKeyOf(page: Page): string {
  const key = new URL(page.url()).searchParams.get('id');
  if (key === null) {
    throw new Error(`the address names no ticket: ${page.url()}`);
  }
  return key;
}

test.describe.serial('a bug from a client, from the form to its closing', () => {
  /** The ticket that the first flow files and the second one answers. */
  let key = '';

  test('a client files a bug with a pasted screenshot; a Globex user cannot see it; staff see it unread', async ({
    page,
    request,
  }) => {
    const title = `The monthly export button does nothing ${uniqueSuffix()}`;

    await signIn(page, SEED.acmeUser.email, seedPassword());
    await page.getByRole('link', { name: 'Nuevo ticket', exact: true }).click();
    await expect(page).toHaveURL(/\/portal\/tickets\/new\/$/);
    await page.getByLabel('Título').fill(title);
    await page
      .getByLabel('Descripción')
      .fill('Pressing Export on the monthly report does nothing.');
    await page
      .getByLabel('Pasos para reproducirlo')
      .fill('1. Open the monthly report.\n2. Press Export.');
    await page.getByLabel('Resultado esperado').fill('A CSV file is downloaded.');
    await page.getByLabel('Resultado real').fill('Nothing happens.');
    await page.getByLabel('Entorno').fill('Firefox 140, Ubuntu 24.04');

    // The screenshot goes into the description, as a pasted image becomes a file of the form.
    await pasteImage(page.locator('#ticket-description'));
    await expect(page.getByText('image.png', { exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Enviar ticket', exact: true }).click();

    await expect(page).toHaveURL(/\/portal\/tickets\/view\/\?id=TK-\d+$/);
    key = ticketKeyOf(page);
    await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible();
    await expect(page.getByRole('img', { name: 'image.png' })).toHaveAttribute('src', /^blob:/);

    // The client's own answer carries the screenshot. Its file is the one a Globex user must not get.
    const acme = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
    const ownView = await request.get(`/api/v1/tickets/${key}`, { headers: bearer(acme) });
    expect(ownView.status()).toBe(200);
    const picture = ((await ownView.json()) as ClientTicketDetailDto).attachments.find(
      (file) => file.file_name === 'image.png',
    );
    if (!picture) {
      throw new Error(`the ticket ${key} has no screenshot in the client's answer`);
    }

    // A Globex user gets the answer for a ticket that does not exist: in the app, in the API, in the file links and in the list.
    await signOut(page);
    await signIn(page, SEED.globexUser.email, seedPassword());
    await page.goto(`/portal/tickets/view/?id=${key}`);
    await expect(
      page.getByRole('alert').filter({ hasText: 'No hay ningún ticket con ese número.' }),
    ).toBeVisible();
    await expect(page.getByRole('heading', { name: title })).toHaveCount(0);

    const globex = await apiSignIn(request, SEED.globexUser.email, seedPassword());
    const denied = await request.get(`/api/v1/tickets/${key}`, { headers: bearer(globex) });
    expect(denied.status()).toBe(404);
    expect(((await denied.json()) as ApiErrorBody).error.code).toBe('not_found');
    const file = await request.get(`/api/v1/attachments/${picture.id}`, {
      headers: bearer(globex),
    });
    expect(file.status()).toBe(404);
    const globexList = (await (
      await request.get('/api/v1/tickets?limit=200', { headers: bearer(globex) })
    ).json()) as ClientTicketList;
    expect(globexList.items.map((item) => item.key)).not.toContain(key);

    // Staff find the ticket in the inbox, in the first tab, marked unread.
    await signOut(page);
    await signIn(page, SEED.member.email, seedPassword());
    await mainNavigation(page)
      .getByRole('link', { name: /^Tickets/ })
      .click();
    await expect(page).toHaveURL(/\/tickets\/$/);
    const row = page.getByRole('row').filter({ hasText: key });
    await expect(row).toContainText(title);
    await expect(row).toContainText('Sin leer');
    await capture(page, '27-staff-inbox');
  });

  test('staff answer, keep an internal note and make a task; the client sees the answer, not the note, and closes', async ({
    page,
    request,
  }) => {
    const suffix = uniqueSuffix();
    const reply = `Thank you for the report, we are reproducing the export now ${suffix}.`;
    const note = `Internal: check the export job logs first ${suffix}.`;
    const clientReply = `Thanks, the answer helped us ${suffix}.`;

    await signIn(page, SEED.member.email, seedPassword());
    await mainNavigation(page)
      .getByRole('link', { name: /^Tickets/ })
      .click();
    await page
      .getByRole('row')
      .filter({ hasText: key })
      .getByRole('link', { name: key, exact: true })
      .click();
    await expect(page).toHaveURL(new RegExp(`/tickets/view/\\?id=${key}$`));
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

    // A public reply: the composer writes it by default, and the client reads it at once.
    await page.getByLabel('Texto', { exact: true }).fill(reply);
    await page.getByRole('button', { name: 'Publicar respuesta', exact: true }).click();
    await expect(page.getByText('Respuesta publicada.', { exact: true })).toBeVisible();
    await expect(page.getByRole('listitem').filter({ hasText: reply })).toContainText(
      'Respuesta pública',
    );

    // An internal note: chosen first, and the button names what it writes.
    await page.getByRole('combobox', { name: 'Qué escribes', exact: true }).click();
    await page.getByRole('option', { name: 'Nota interna', exact: true }).click();
    await expect(page.getByText('Se escribirá una nota interna', { exact: false })).toBeVisible();
    await page.getByLabel('Texto', { exact: true }).fill(note);
    await page.getByRole('button', { name: 'Añadir nota interna', exact: true }).click();
    await expect(page.getByText('Nota interna añadida.', { exact: true })).toBeVisible();
    await expect(page.getByRole('listitem').filter({ hasText: note })).toContainText(
      'Nota interna',
    );

    // A task from the ticket: it needs its own title, because the ticket's title is the client's text (security review).
    await page.getByRole('button', { name: 'Crear tarea', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Crear tarea desde el ticket', exact: true });
    await expect(dialog).toBeVisible();
    await dialog.getByLabel('Proyecto', { exact: true }).click();
    await page.getByRole('option', { name: 'INT · Internal', exact: true }).click();
    await dialog
      .getByLabel('Título de la tarea', { exact: true })
      .fill('Revisar el formulario de contacto');
    await dialog.getByRole('button', { name: 'Crear tarea', exact: true }).click();
    await expect(
      page.getByText('Tarea creada y vinculada al ticket.', { exact: true }),
    ).toBeVisible();
    await expect(dialog).toHaveCount(0);
    const linked = page.getByRole('region', { name: 'Tareas vinculadas', exact: true });
    await expect(linked.getByRole('link', { name: /^INT-\d+$/ })).toBeVisible();
    // The first answer moves a new ticket on: it is under review now.
    await expect(page.getByRole('combobox', { name: 'Estado', exact: true })).toContainText(
      'Revisado',
    );
    await capture(page, '28-staff-ticket-thread');

    // The client finds the ticket unread, sees the answer marked as the team's, and not the note.
    await signOut(page);
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await mainNavigation(page)
      .getByRole('link', { name: /^Tickets/ })
      .click();
    await expect(page).toHaveURL(/\/portal\/tickets\/$/);
    await expect(page.getByRole('row').filter({ hasText: key })).toContainText('Sin leer');
    await expect(
      mainNavigation(page).getByRole('link', { name: /^Tickets \d+ sin leer$/ }),
    ).toBeVisible();
    await page.getByRole('link', { name: key, exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`/portal/tickets/view/\\?id=${key}$`));
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await expect(page.getByRole('listitem').filter({ hasText: reply })).toContainText('Equipo');
    await expect(page.getByText(note, { exact: false })).toHaveCount(0);

    const acme = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
    const clientView = await request.get(`/api/v1/tickets/${key}`, { headers: bearer(acme) });
    expect(clientView.status()).toBe(200);
    expect(await clientView.text()).not.toContain(note);

    // The client replies and then closes the ticket; the thread stays and takes no more messages.
    await page.getByLabel('Tu respuesta', { exact: true }).fill(clientReply);
    await page.getByRole('button', { name: 'Enviar respuesta', exact: true }).click();
    await expect(page.getByText('Respuesta enviada.', { exact: true })).toBeVisible();
    await expect(page.getByRole('listitem').filter({ hasText: clientReply })).toBeVisible();

    await page.getByRole('button', { name: 'Cerrar ticket', exact: true }).click();
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: 'Cerrar ticket', exact: true })
      .click();
    await expect(page.getByText('Ticket cerrado.', { exact: true })).toBeVisible();
    await expect(
      page.getByText('Este ticket está cerrado o rechazado', { exact: false }),
    ).toBeVisible();
    await expect(page.getByLabel('Tu respuesta', { exact: true })).toHaveCount(0);

    // Staff still hold the note, and the ticket reads closed through the API.
    const member = await apiSignIn(request, SEED.member.email, seedPassword());
    const closed = (await (
      await request.get(`/api/v1/tickets/${key}`, { headers: bearer(member) })
    ).json()) as TicketDetailDto;
    expect(closed.status).toBe('closed');
    expect(
      closed.messages.some(
        (message: TicketMessageDto) => message.visibility === 'internal' && message.body === note,
      ),
    ).toBe(true);
  });
});

test('a draft written through the API reaches the client only after staff send it', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const draft = `We can offer the dark theme from March ${suffix}.`;

  // A script of the team writes the draft with its own personal token, so the draft is recorded as made through the API.
  const member = await apiSignIn(request, SEED.member.email, seedPassword());
  const token = await apiCreateToken(request, member, `Draft script ${suffix}`, 30);
  const written = await request.post(`/api/v1/tickets/${SEEDED_TICKET}/messages`, {
    data: { body: draft, visibility: 'public', draft: true },
    headers: bearer(token),
  });
  expect(written.status()).toBe(201);
  const message = (await written.json()) as TicketMessageDto;
  expect(message.state).toBe('draft');
  expect(message.drafted_via).toBe('api');

  // Through the API the client's answer has no trace of the draft.
  const acme = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
  const clientView = await request.get(`/api/v1/tickets/${SEEDED_TICKET}`, {
    headers: bearer(acme),
  });
  expect(clientView.status()).toBe(200);
  expect(await clientView.text()).not.toContain(draft);

  // On the client's screen there is no draft, and no internal note either.
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.goto(`/portal/tickets/view/?id=${SEEDED_TICKET}`);
  await expect(page.getByRole('heading', { level: 1, name: SEEDED_TICKET_TITLE })).toBeVisible();
  await expect(page.getByText(draft, { exact: false })).toHaveCount(0);
  await expect(
    page.getByText('Ask design whether the portal palette is ready', { exact: false }),
  ).toHaveCount(0);

  // Staff see the draft apart from the thread, with its label, and the internal note of the seed next to it.
  await signOut(page);
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto(`/tickets/view/?id=${SEEDED_TICKET}`);
  await expect(page.getByRole('heading', { name: 'Borradores (1)', exact: true })).toBeVisible();
  const draftRow = page.getByRole('listitem').filter({ hasText: draft });
  await expect(draftRow).toContainText('Borrador');
  await expect(draftRow).not.toContainText('Redactado con Claude');
  await expect(
    page.getByRole('listitem').filter({ hasText: 'Ask design whether the portal palette' }),
  ).toContainText('Nota interna');
  await capture(page, '29-staff-ticket-draft-note');

  // Only the send makes the draft a public reply.
  await draftRow.getByRole('button', { name: 'Enviar al cliente', exact: true }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Enviar al cliente', exact: true })
    .click();
  await expect(page.getByText('Borrador enviado al cliente.', { exact: true })).toBeVisible();
  await expect(page.getByRole('heading', { name: /^Borradores/ })).toHaveCount(0);
  await expect(page.getByRole('listitem').filter({ hasText: draft })).toContainText(
    'Respuesta pública',
  );

  // Now the client reads it, marked as the team's.
  await signOut(page);
  await signIn(page, SEED.acmeUser.email, seedPassword());
  await page.goto(`/portal/tickets/view/?id=${SEEDED_TICKET}`);
  await expect(page.getByRole('listitem').filter({ hasText: draft })).toContainText('Equipo');
});
