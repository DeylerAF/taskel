import path from 'node:path';
import type { APIRequestContext, Page } from '@playwright/test';
import { expect, test } from '../support/test';
import { apiCreateToken, apiSignIn } from '../support/api';
import { apiFindConnection, apiSetConnectionAddress } from '../support/assistant';
import { baseUrl, standInUrl } from '../support/config';
import { callTool } from '../support/mcp';
import { CLIENT_NAME, catchCallback, exchangeCode, startAuthorization } from '../support/oauth';
import { mainNavigation, signIn, signOut } from '../support/ui';
import { TYPE_DELAY_MS, Walk, readScript } from './script';

// The demonstration walk (docs/demo.md, milestone M7-C): one browser page follows the script step by step on a server filled by
// `seed --demo`. Each step does its actions, then its words must be on the screen, and its screen is saved under the name the
// script gives it. The MCP steps are real calls to the endpoint, made with a personal token that this spec creates for the
// administrator, so the app shows what they wrote with the mark "vía Claude". No model provider is called: the connection of the
// assistant points at the stand-in, which the server lists as its only custom origin for this run (scripts/demo.sh).

const ROOT = path.resolve(__dirname, '..', '..', '..');
const OUT = path.join(ROOT, 'target', 'demo');
const VIDEO = path.join(OUT, 'video', 'taskel-walk.webm');

/** The accounts of `seed --demo` that the walk signs in with (server/src/seed/demo.rs). */
const JANE = 'jane.doe@demo.test';
const ALICE = 'alice.smith@demo.test';
const DAVE = 'dave.miller@initech.test';

/** The name of the client in the activity log and the token of the walk's Claude. */
const CLAUDE = 'Claude';

/** The assistant's connection, its key (a key of the stand-in: it names no failure word) and the model the walk picks. */
const CONNECTION = 'Anthropic de demostración';
const KEY = 'clave-de-demostracion';
const MODEL = 'claude-haiku-5-5';

/** The task of Jane that the walk starts a timer on, and the one that a ticket becomes. */
const TASK = 'Documentar los límites del asistente';
const TASK_FROM_TICKET = 'Revisar el cálculo del envío a Canarias';

/**
 * The bug that Dave tells the assistant. The assistant takes its first line as the title and copies the whole message into the
 * description, so the client sends the title only and then writes the details into the description himself.
 */
const BUG_TITLE = 'El envío a Canarias se cobra dos veces';
const BUG_DETAILS =
  'En los pedidos a Canarias, el coste de envío aparece dos veces en el resumen de la compra. Pasa con cualquier pedido de más de 50 euros desde el lunes.';
const BUG_FOLLOW_UP = 'Lo he visto en el móvil y en el ordenador.';
const BUG_STEPS = `1. Añadir al carrito un producto de más de 50 euros.
2. Elegir envío a Canarias.
3. Ver el resumen: el envío sale dos veces.`;

/** What the team answers, and the internal note that goes with it. */
const REPLY =
  'Gracias por avisarnos. Lo revisamos hoy y te contamos el resultado en este mismo ticket.';
const NOTE = 'Revisar el cálculo del envío a Canarias en el carrito antes de responder.';

/** The ticket of another client that Claude triages, and the draft that Claude writes for Dave's ticket. */
const TRIAGE_TITLE = '¿Cómo cancelo una cita que ya envié?';
const DRAFT =
  'Hola, Dave. Ya sabemos la causa: el coste de envío a Canarias se suma dos veces al calcular el resumen. Lo corregimos esta semana y te confirmamos el cambio por este mismo ticket.';

/** The consent page's question. */
const CONSENT_TITLE = '¿Conectar esta aplicación a Taskel?';

const MCP = `${baseUrl()}/mcp`;

/** The password of the demonstration accounts: `TASKEL_DEMO_PASSWORD`, which scripts/demo.sh sets for the seed and for the walk. */
function demoPassword(): string {
  const value = process.env.TASKEL_DEMO_PASSWORD;
  if (!value) {
    throw new Error(
      'TASKEL_DEMO_PASSWORD is not set: scripts/demo.sh sets it for the seed and the walk',
    );
  }
  return value;
}

/** The settings' section navigation, at the current width. */
const settingsSections = (page: Page) =>
  page.getByRole('navigation', { name: 'Secciones de ajustes' });

/** The chat beside the new-ticket form: the same section the suite's assistant tests name. */
const CHAT = '#assistant-panel';

/** Types one message into the assistant's chat, one character at a time, and waits until its answer has arrived in full. */
async function sendToAssistant(page: Page, text: string): Promise<void> {
  const answered = page.waitForEvent(
    'requestfinished',
    (request) =>
      request.method() === 'POST' &&
      /\/api\/v1\/assistant\/sessions\/[^/]+\/messages$/.test(new URL(request.url()).pathname),
  );
  const box = page.getByLabel('Tu mensaje', { exact: true });
  await box.click();
  await box.pressSequentially(text, { delay: TYPE_DELAY_MS });
  await page.getByRole('button', { name: 'Enviar mensaje', exact: true }).click();
  await answered;
}

/** The id of a ticket that the page opened (`/…/view/?id=TK-1026`). */
function ticketKeyOf(page: Page): string {
  const key = new URL(page.url()).searchParams.get('id');
  if (!key || !/^TK-\d+$/.test(key)) {
    throw new Error(`the page shows no ticket: ${page.url()}`);
  }
  return key;
}

/** A tool's structured answer, read as the JSON the tool returned. */
function answerOf(result: { structuredContent?: unknown }): Record<string, unknown> {
  return (result.structuredContent ?? {}) as Record<string, unknown>;
}

/** The row of a list answer that holds `title` (the titles of client tickets sit under external_content). */
function rowWith(answer: Record<string, unknown>, title: string): Record<string, unknown> {
  const rows = (answer.items ?? []) as Record<string, unknown>[];
  const row = rows.find((candidate) => JSON.stringify(candidate).includes(title));
  if (!row) {
    throw new Error(`no ticket of the answer holds “${title}”`);
  }
  return row;
}

/** The minutes of a duration as the app writes it: `16 h 46 min`, `2 h`, `45 min`. */
function minutesOf(text: string): number {
  const hours = /(\d+) h\b/.exec(text);
  const minutes = /(\d+) min\b/.exec(text);
  if (!hours && !minutes) {
    throw new Error(`no duration in “${text}”`);
  }
  return (hours ? Number(hours[1]) * 60 : 0) + (minutes ? Number(minutes[1]) : 0);
}

/** A call of the endpoint that must succeed: a refused call fails the walk with the tool's words. */
async function callOk(
  request: APIRequestContext,
  token: string,
  name: string,
  args: Record<string, unknown>,
): Promise<Record<string, unknown>> {
  const result = await callTool(request, MCP, token, name, args, CLAUDE);
  if (result.isError) {
    throw new Error(`${name} was refused: ${JSON.stringify(result.structuredContent)}`);
  }
  return answerOf(result);
}

test('the demonstration walk follows docs/demo.md from its first step to its last', async ({
  page,
  request,
}) => {
  const scenes = readScript();
  const walk = new Walk(page, scenes, {
    screens: path.join(OUT, 'screens'),
    frames: path.join(OUT, 'frames'),
    out: OUT,
  });
  await walk.start();
  const password = demoPassword();

  // The state the steps share: the token of the walk's Claude, the ticket of the bug and the client's sign-in request.
  let claudeToken = '';
  let ticketKey = '';
  let started: Awaited<ReturnType<typeof startAuthorization>> | null = null;

  await walk.step(1, async () => {
    await signIn(page, JANE, password);
    await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
    await settingsSections(page).getByRole('link', { name: 'Administración', exact: true }).click();
    await expect(page).toHaveURL(/\/settings\/administration\/ai-models\/$/);

    await page.getByRole('button', { name: 'Añadir conexión', exact: true }).click();
    const adding = page.getByRole('dialog');
    await adding.getByRole('combobox', { name: 'Proveedor', exact: true }).click();
    await page.getByRole('option', { name: 'Anthropic API', exact: true }).click();
    await adding.getByLabel('Nombre', { exact: true }).fill(CONNECTION);
    await adding.getByLabel('Clave de API', { exact: true }).fill(KEY);
    const created = page.waitForResponse(
      (response) =>
        response.request().method() === 'POST' &&
        new URL(response.url()).pathname === '/api/v1/admin/model-connections',
    );
    await adding.getByRole('button', { name: 'Guardar conexión', exact: true }).click();
    expect((await created).status()).toBe(201);
    await expect(page.getByRole('dialog')).toHaveCount(0);

    // The panel sets no address. This demonstration's operator gives the connection the stand-in's address through the API, as
    // the gates do: the server lists that origin and no other.
    const admin = await apiSignIn(request, JANE, password);
    const connection = await apiFindConnection(request, admin, CONNECTION);
    await apiSetConnectionAddress(request, admin, connection.id, standInUrl());
    await page.reload();

    const row = page.getByRole('row').filter({ hasText: CONNECTION });
    await row.getByRole('button', { name: 'Probar', exact: true }).click();
    await expect(
      page.getByText('Clave aceptada: 7 modelos disponibles.', { exact: true }),
    ).toBeVisible();
    await page.getByRole('combobox', { name: 'Conexión', exact: true }).click();
    await page.getByRole('option', { name: `${CONNECTION} · Anthropic API` }).click();
    await page
      .getByRole('group', { name: 'Sugerencias de modelo' })
      .getByRole('button', { name: MODEL, exact: true })
      .click();
    await page.getByRole('combobox', { name: 'Esfuerzo', exact: true }).click();
    await page.getByRole('option', { name: 'Alto', exact: true }).click();
    await page.getByRole('button', { name: 'Guardar asistente', exact: true }).click();
    await expect(page.getByText('Asistente guardado.', { exact: true })).toBeVisible();
  });

  await walk.step(2, async () => {
    await mainNavigation(page).getByRole('link', { name: 'Inicio', exact: true }).click();
    await expect(page).toHaveURL(/\/dashboard\/$/);
  });

  await walk.step(3, async () => {
    await mainNavigation(page).getByRole('link', { name: 'Mis tareas', exact: true }).click();
    await page.getByText(TASK, { exact: true }).first().click();
    // The task opens in its sheet: the timer buttons of the sheet, not the one of the top bar, which the sheet covers.
    const sheet = page.getByRole('dialog', { name: /^Tarea / });
    await sheet.getByRole('button', { name: 'Iniciar temporizador', exact: true }).click();
    await expect(page.getByText('Temporizador iniciado.', { exact: true })).toBeVisible();
    // The timer runs for a few seconds, so the activity of the task shows both of its marks.
    await page.waitForTimeout(3000);
    await sheet.getByRole('button', { name: 'Detener temporizador', exact: true }).click();
    await expect(page.getByText('Temporizador detenido.', { exact: true })).toBeVisible();
    // The activity is at the foot of the sheet: it is brought into the screen before the screen is saved.
    await sheet.getByRole('heading', { name: 'Actividad', exact: true }).scrollIntoViewIfNeeded();
  });

  await walk.step(4, async () => {
    // The task sheet of step 3 is closed first: while a dialog is open, the rest of the page is hidden from the people who read it.
    await page
      .getByRole('dialog', { name: /^Tarea / })
      .getByRole('button', { name: 'Cerrar', exact: true })
      .click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await signOut(page);
    await signIn(page, DAVE, password);
    await page.getByRole('link', { name: 'Nuevo ticket', exact: true }).first().click();
    await expect(
      page.getByRole('heading', { name: 'Asistente de tickets', exact: true }).first(),
    ).toBeVisible();
    await sendToAssistant(page, BUG_TITLE);
    await expect(page.getByLabel('Título', { exact: true })).toHaveValue(BUG_TITLE);
    await expect(page.locator(CHAT)).toContainText('El asistente ha escrito: Título, Descripción.');
    // The client writes the details into the description himself, in place of the first line the assistant copied.
    await page.getByLabel('Descripción', { exact: true }).fill(BUG_DETAILS);
    await sendToAssistant(page, BUG_FOLLOW_UP);
    await expect(page.locator(CHAT)).toContainText('Gracias, lo he anotado.');
    await page.getByLabel('Pasos para reproducirlo', { exact: true }).fill(BUG_STEPS);
  });

  await walk.step(5, async () => {
    await page.getByRole('button', { name: 'Enviar ticket', exact: true }).click();
    await expect(page).toHaveURL(/\/portal\/tickets\/view\/\?id=TK-\d+$/);
    ticketKey = ticketKeyOf(page);
    await expect(page.getByText(BUG_TITLE, { exact: true }).first()).toBeVisible();
  });

  await walk.step(6, async () => {
    await signOut(page);
    await signIn(page, ALICE, password);
    await mainNavigation(page)
      .getByRole('link', { name: /^Tickets/ })
      .click();
    await page.getByText(BUG_TITLE, { exact: true }).first().click();
    await expect(page).toHaveURL(/\/tickets\/view\/\?id=TK-\d+$/);
    await page.getByLabel('Texto', { exact: true }).fill(REPLY);
    await page.getByRole('button', { name: 'Publicar respuesta', exact: true }).click();
    await expect(page.getByText('Respuesta publicada.', { exact: true })).toBeVisible();
    await page.getByLabel('Qué escribes', { exact: true }).click();
    await page.getByRole('option', { name: 'Nota interna', exact: true }).click();
    await page.getByLabel('Texto', { exact: true }).fill(NOTE);
    await page.getByRole('button', { name: 'Añadir nota interna', exact: true }).click();
    await expect(page.getByText('Nota interna añadida.', { exact: true })).toBeVisible();
  });

  await walk.step(7, async () => {
    await page.getByRole('button', { name: 'Crear tarea', exact: true }).first().click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Proyecto', { exact: true }).click();
    await page.getByRole('option', { name: /Tienda online/ }).click();
    await dialog.getByLabel('Título de la tarea', { exact: true }).fill(TASK_FROM_TICKET);
    await dialog.getByRole('button', { name: 'Crear tarea', exact: true }).click();
    await expect(
      page.getByText('Tarea creada y vinculada al ticket.', { exact: true }),
    ).toBeVisible();
  });

  await walk.step(8, async () => {
    await signOut(page);
    await signIn(page, JANE, password);
    const session = await apiSignIn(request, JANE, password);
    claudeToken = await apiCreateToken(request, session, CLAUDE, 30);
    const summary = await callOk(request, claudeToken, 'get_dashboard_summary', {});
    const claudeMinutes = Number(summary.my_minutes_this_week);
    expect(claudeMinutes, 'the week Claude reads has hours').toBeGreaterThan(0);
    await mainNavigation(page).getByRole('link', { name: 'Tiempo', exact: true }).click();
    await expect(page.getByText('Esta semana', { exact: true }).first()).toBeVisible();
    // The page's total of the same week is the figure that Claude read.
    const total = page.getByText(/^Total de la semana:/).first();
    await expect(total).toBeVisible();
    expect(
      minutesOf((await total.textContent()) ?? ''),
      'the time page shows the hours that Claude read',
    ).toBe(claudeMinutes);
  });

  await walk.step(9, async () => {
    const found = await callOk(request, claudeToken, 'search_tickets', { status: ['new'] });
    const triage = rowWith(found, TRIAGE_TITLE);
    await callOk(request, claudeToken, 'update_ticket', {
      key: triage.key,
      status: 'triaged',
      priority: 'low',
      assignee: 'me',
    });
    await callOk(request, claudeToken, 'reply_to_ticket', { key: ticketKey, body: DRAFT });
    await mainNavigation(page).getByRole('link', { name: 'Actividad', exact: true }).click();
    await expect(page.getByText('vía Claude', { exact: true }).first()).toBeVisible();
  });

  await walk.step(10, async () => {
    await mainNavigation(page)
      .getByRole('link', { name: /^Tickets/ })
      .click();
    // The ticket was triaged in step 7, so it is no longer among the new ones: the list of all tickets finds it.
    await page.getByRole('tab', { name: 'Todos', exact: true }).click();
    await page.getByPlaceholder('Título o clave, como TK-1001').fill(ticketKey);
    await page.getByText(BUG_TITLE, { exact: true }).first().click();
    await page.getByRole('button', { name: 'Enviar al cliente', exact: true }).click();
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: 'Enviar al cliente', exact: true })
      .click();
    await expect(page.getByText('Borrador enviado al cliente.', { exact: true })).toBeVisible();
  });

  await walk.step(11, async () => {
    await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
    await settingsSections(page).getByRole('link', { name: 'Claude', exact: true }).click();
    await expect(page).toHaveURL(/\/settings\/connect-claude\/$/);
  });

  await walk.step(12, async () => {
    // Claude Code asks for a connection: its request reaches the consent page of this browser, which the staff member sees.
    started = await startAuthorization(page);
    await page.goto(started.consentUrl);
    await expect(page.getByText(CONSENT_TITLE, { exact: true })).toBeVisible();
  });

  await walk.step(13, async () => {
    if (!started) {
      throw new Error('the connection was not requested');
    }
    const callback = catchCallback(page);
    await page.getByRole('button', { name: 'Aprobar', exact: true }).click();
    const answer = await callback;
    expect(answer.searchParams.get('state')).toBe(started.state);
    const code = answer.searchParams.get('code');
    if (!code) {
      throw new Error('the approval sent no code');
    }
    // Claude Code exchanges the code, then calls the endpoint with the token it got: no token was pasted by a person.
    const issued = await exchangeCode(request, code, started.verifier);
    const me = await callTool(request, MCP, issued.access_token, 'get_me', {}, CLIENT_NAME);
    expect(JSON.stringify(me), 'the connection acts as the staff member').toContain(JANE);
    await page.goto('/settings/connected-applications/');
  });

  await walk.finish(VIDEO);
});
