import type { APIRequestContext, Locator, Page } from '@playwright/test';
import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { seedPassword, standInRequestedModels, uniqueSuffix } from './support/config';
import { apiSignIn } from './support/api';
import {
  apiAssistantOff,
  apiSaveAssistant,
  apiStaffTicket,
  apiStandInConnection,
} from './support/assistant';
import { capture, mainNavigation, signIn, signOut } from './support/ui';
import type { AssistantStatusDto } from '../src/types/api';

// The ticket assistant on the new-ticket page (docs/milestones/M6-assistant.md, App and Tests; M6-C). The model is the stand-in of
// the providers (`scripts/e2e.sh`): the first message of a conversation gets a tool call that fills the bug from its text, the
// answer after the tool's result is a question that names the model it was asked for, and a message with the word REFUSE is
// refused. Each test sets the assistant up through the API and switches it off at its end, so the portal's other tests see the
// plain form.

const PHONE = { width: 390, height: 844 };

/** The chat beside the form: the section with the id that the toggle of a narrow screen names. */
const CHAT = '#assistant-panel';

/** The top left corner of an element in the page, not in the window: a scroll of the window moves nothing in it. */
function pagePosition(locator: Locator): Promise<{ x: number; y: number }> {
  return locator.evaluate((element) => {
    const box = element.getBoundingClientRect();
    return { x: box.left + window.scrollX, y: box.top + window.scrollY };
  });
}

/** The new-ticket page, as a client opens it. */
async function openNewTicket(page: Page): Promise<void> {
  await page.goto('/portal/tickets/new/');
  await expect(page.getByRole('heading', { name: 'Nuevo ticket', exact: true })).toBeVisible();
}

/**
 * Sends one message of the chat and waits until its answer has arrived in full (the stream of `POST …/messages` is finished).
 * The text is typed into the box the way a person types it.
 */
async function sendMessage(page: Page, text: string): Promise<void> {
  const answered = page.waitForEvent(
    'requestfinished',
    (request) =>
      request.method() === 'POST' &&
      /\/api\/v1\/assistant\/sessions\/[^/]+\/messages$/.test(new URL(request.url()).pathname),
  );
  await page.getByLabel('Tu mensaje', { exact: true }).fill(text);
  await page.getByRole('button', { name: 'Enviar mensaje', exact: true }).click();
  await answered;
}

/**
 * The distinct models that the stand-in was asked for since its first `count` requests (`count` is the length of the list before the
 * send). A conversation that keeps its model asks for that model only, so the list has one entry.
 */
async function askedModelsSince(count: number): Promise<string[]> {
  return [...new Set((await standInRequestedModels()).slice(count))];
}

/** The AI models section, as an administrator opens it through the settings. */
async function openAiModels(page: Page): Promise<void> {
  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await page
    .getByRole('navigation', { name: 'Secciones de ajustes' })
    .getByRole('link', { name: 'Administración', exact: true })
    .click();
  await expect(page).toHaveURL(/\/settings\/administration\/ai-models\/$/);
}

/** The page has no horizontal scroll: its content is no wider than the screen. */
async function expectNoSideScroll(page: Page): Promise<void> {
  const width = await page.evaluate(() => document.documentElement.clientWidth);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
    width,
  );
}

test('a client writes a bug with the assistant, edits a field by hand, and files it; staff see the label', async ({
  page,
  request,
  browser,
  cspWatch,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const connection = await apiStandInConnection(
    request,
    admin,
    'anthropic',
    `Anthropic asistente ${suffix}`,
    `stand-in-key-anthropic-${suffix}`,
  );
  await apiSaveAssistant(request, admin, {
    connection_id: connection.id,
    model: 'claude-haiku-5-5',
    effort: 'high',
    allow_training: false,
  });
  try {
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await openNewTicket(page);
    const chat = page.locator(CHAT);
    await expect(
      chat.getByRole('heading', { name: 'Asistente de tickets', exact: true }),
    ).toBeVisible();
    await expect(chat).toContainText('Este asistente es una IA de Anthropic.');
    await expect(chat).toContainText('Puedes rellenar el formulario a mano en cualquier momento.');
    await expect(chat).not.toContainText('puede usarse para entrenar');
    await capture(page, '52-ticket-chat-empty-wide');

    // The first message: the form takes its title and its description, and the chat says what it wrote.
    const first = 'The export button on the reports page does nothing when I click it.';
    await sendMessage(page, first);
    const title = page.getByLabel('Título', { exact: true });
    await expect(title).toHaveValue(first);
    await expect(page.getByLabel('Descripción', { exact: true })).toHaveValue(first);
    await expect(chat).toContainText('El asistente ha escrito: Título, Descripción.');
    await expect(chat).toContainText('Which steps reproduce the problem?');
    // A bug asks for its report fields, which the list of what is missing names until they are written.
    await expect(
      chat.getByRole('button', { name: 'Pasos para reproducirlo', exact: true }),
    ).toBeVisible();
    await capture(page, '54-ticket-chat-conversation-wide');

    // A hand edit is the person's: the title and the steps are typed by hand, and the next message carries them.
    const edited = 'Export button does nothing on the reports page';
    const steps = '1. Open Reports.\n2. Press Export.';
    await title.fill(edited);
    await page.getByLabel('Pasos para reproducirlo', { exact: true }).fill(steps);
    await expect(
      chat.getByRole('button', { name: 'Pasos para reproducirlo', exact: true }),
    ).toHaveCount(0);
    await sendMessage(page, 'It happens on Firefox 140 on Ubuntu 24.04.');
    await expect(chat).toContainText('Thank you, I have noted it.');
    await expect(title).toHaveValue(edited);
    await expect(page.getByLabel('Pasos para reproducirlo', { exact: true })).toHaveValue(steps);

    // The conversation survives a reload: its turns come back, and the form takes the draft that the conversation stored.
    await page.reload();
    await expect(chat).toContainText('It happens on Firefox 140 on Ubuntu 24.04.');
    await expect(chat).toContainText('Which steps reproduce the problem?');
    await expect(title).toHaveValue(edited);
    await expect(page.getByLabel('Pasos para reproducirlo', { exact: true })).toHaveValue(steps);

    // A refusal is said in one sentence, and the text stays in the box for another try.
    const refused = 'REFUSE: write it in another way.';
    await sendMessage(page, refused);
    await expect(chat.getByRole('alert')).toContainText('El asistente no puede responder a esto.');
    await expect(page.getByLabel('Tu mensaje', { exact: true })).toHaveValue(refused);

    // The form files the ticket with its own button; the conversation that wrote it is named in the ticket.
    await page.getByRole('button', { name: 'Enviar ticket', exact: true }).click();
    await expect(page).toHaveURL(/\/portal\/tickets\/view\/\?id=TK-\d+$/);
    const key = new URL(page.url()).searchParams.get('id');
    if (key === null) {
      throw new Error('the new ticket has no key in its address');
    }
    await expect(page.getByText(edited).first()).toBeVisible();

    const ticket = await apiStaffTicket(request, admin, key);
    expect(ticket.source).toBe('assistant');
    expect(ticket.title).toBe(edited);
    expect(ticket.description).toBe(first);
    expect(ticket.kind).toBe('bug');
    expect(ticket.steps_to_reproduce).toBe(steps);

    // Staff see that the ticket was written with the assistant.
    const staff = await browser.newContext();
    await cspWatch.watch(staff);
    try {
      const staffPage = await staff.newPage();
      await signIn(staffPage, SEED.admin.email, seedPassword());
      await staffPage.goto(`/tickets/view/?id=${encodeURIComponent(key)}`);
      await expect(staffPage.getByText('Escrito con el asistente', { exact: true })).toBeVisible();
      await capture(staffPage, '60-staff-ticket-written-with-assistant');
    } finally {
      await staff.close();
    }
  } finally {
    await apiAssistantOff(request, admin);
  }
});

test('a conversation keeps the model it started with; the next conversation takes the model the administrator chose', async ({
  page,
  request,
  browser,
  cspWatch,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const anthropic = await apiStandInConnection(
    request,
    admin,
    'anthropic',
    `Anthropic cambio ${suffix}`,
    `stand-in-key-anthropic-${suffix}`,
  );
  const meta = await apiStandInConnection(
    request,
    admin,
    'meta',
    `Meta cambio ${suffix}`,
    `stand-in-key-meta-${suffix}`,
  );
  await apiSaveAssistant(request, admin, {
    connection_id: anthropic.id,
    model: 'claude-haiku-5-5',
    effort: 'high',
    allow_training: false,
  });
  const administrator = await browser.newContext();
  await cspWatch.watch(administrator);
  try {
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await openNewTicket(page);
    const chat = page.locator(CHAT);
    // The answers do not name the model: the model that each request asked for is read from the stand-in (milestone M7 review).
    let asked = (await standInRequestedModels()).length;
    await sendMessage(page, 'The sync icon never stops turning.');
    await expect(chat).toContainText('Which steps reproduce the problem?');
    expect(await askedModelsSince(asked)).toEqual(['claude-haiku-5-5']);

    // The administrator chooses the other provider and its model, in the panel.
    const panel = await administrator.newPage();
    await signIn(panel, SEED.admin.email, seedPassword());
    await openAiModels(panel);
    await panel.getByRole('combobox', { name: 'Conexión', exact: true }).click();
    await panel.getByRole('option', { name: `${meta.label} · Meta Model API` }).click();
    await panel.getByLabel('Modelo', { exact: true }).fill('muse-ember-1.0');
    await panel.getByRole('button', { name: 'Guardar asistente', exact: true }).click();
    await expect(panel.getByText('Asistente guardado.', { exact: true })).toBeVisible();

    // The conversation that is open keeps the model it started with.
    asked = (await standInRequestedModels()).length;
    await sendMessage(page, 'The sync icon also freezes the window.');
    await expect(chat).toContainText('Thank you, I have noted it.');
    expect(await askedModelsSince(asked)).toEqual(['claude-haiku-5-5']);
    // Reloaded, the open conversation still names the company it started with: its notice follows the session, not the settings.
    await page.reload();
    await expect(chat).toContainText('Este asistente es una IA de Anthropic.');

    // A new conversation starts from the settings of now: its notice names the new company, and its answer the new model.
    await page.getByRole('button', { name: 'Empezar de nuevo', exact: true }).click();
    await page.reload();
    await expect(chat).toContainText('Este asistente es una IA de Meta.');
    asked = (await standInRequestedModels()).length;
    await sendMessage(page, 'A new report: the chart is empty.');
    await expect(chat).toContainText('Which steps reproduce the problem?');
    expect(await askedModelsSince(asked)).toEqual(['muse-ember-1.0']);
  } finally {
    await administrator.close();
    await apiAssistantOff(request, admin);
  }
});

test('without AI consent, or with no connection chosen, the new-ticket page is the plain form', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const connection = await apiStandInConnection(
    request,
    admin,
    'anthropic',
    `Anthropic sin consentimiento ${suffix}`,
    `stand-in-key-anthropic-${suffix}`,
  );
  await apiSaveAssistant(request, admin, {
    connection_id: connection.id,
    model: 'claude-haiku-5-5',
    effort: 'high',
    allow_training: false,
  });
  try {
    // A client of a company whose AI consent is off sees the form and nothing of the chat, though the assistant is on.
    await signIn(page, SEED.globexUser.email, seedPassword());
    await openNewTicket(page);
    await expect(page.locator(CHAT)).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Escribir con el asistente' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Enviar ticket', exact: true })).toBeVisible();

    // A client whose company has consent, while no connection is chosen, sees the same plain form.
    await apiAssistantOff(request, admin);
    await signOut(page);
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await openNewTicket(page);
    await expect(page.locator(CHAT)).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Escribir con el asistente' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Enviar ticket', exact: true })).toBeVisible();
    await capture(page, '59-ticket-form-without-assistant');
  } finally {
    await apiAssistantOff(request, admin);
  }
});

test('a training model is named in the notice, on a wide and on a narrow screen', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const meta = await apiStandInConnection(
    request,
    admin,
    'meta',
    `Meta de entrenamiento ${suffix}`,
    `stand-in-key-meta-${suffix}`,
  );
  try {
    // The administrator chooses a contributor model: the switch is what allows it, and the panel keeps the warning.
    await signIn(page, SEED.admin.email, seedPassword());
    await openAiModels(page);
    await page.getByRole('combobox', { name: 'Conexión', exact: true }).click();
    await page.getByRole('option', { name: `${meta.label} · Meta Model API` }).click();
    await page.getByLabel('Modelo', { exact: true }).fill('muse-spark-1.3-contributor');
    await page
      .getByRole('switch', { name: 'Permitir modelos que entrenan con el contenido' })
      .click();
    await expect(page.getByRole('note')).toContainText('entrenar');
    await page.getByRole('button', { name: 'Guardar asistente', exact: true }).click();
    await expect(page.getByText('Asistente guardado.', { exact: true })).toBeVisible();
    await capture(page, '56-admin-assistant-training');
    await signOut(page);

    // A client sees the notice that the conversation may train the provider's models, wide and narrow.
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await openNewTicket(page);
    const chat = page.locator(CHAT);
    const training =
      'Con este modelo, lo que escribas puede usarse para entrenar a los modelos de Meta.';
    await expect(chat).toContainText('Este asistente es una IA de Meta.');
    await expect(chat).toContainText(training);
    await capture(page, '57-ticket-chat-training-wide');

    await page.setViewportSize(PHONE);
    await page.reload();
    await expect(chat).toBeHidden();
    await page.getByRole('button', { name: 'Escribir con el asistente', exact: true }).click();
    await expect(chat).toBeVisible();
    await expect(chat).toContainText(training);
    await expectNoSideScroll(page);
    await capture(page, '58-ticket-chat-training-narrow');
  } finally {
    await apiAssistantOff(request, admin);
  }
});

test('on a phone the chat opens above the form, and a conversation fits the screen', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const connection = await apiStandInConnection(
    request,
    admin,
    'anthropic',
    `Anthropic teléfono ${suffix}`,
    `stand-in-key-anthropic-${suffix}`,
  );
  await apiSaveAssistant(request, admin, {
    connection_id: connection.id,
    model: 'claude-haiku-5-5',
    effort: 'high',
    allow_training: false,
  });
  try {
    await page.setViewportSize(PHONE);
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await openNewTicket(page);
    const chat = page.locator(CHAT);
    await expect(chat).toBeHidden();
    await page.getByRole('button', { name: 'Escribir con el asistente', exact: true }).click();
    await expect(chat).toBeVisible();
    await expect(
      chat.getByRole('heading', { name: 'Asistente de tickets', exact: true }),
    ).toBeVisible();
    await capture(page, '53-ticket-chat-empty-narrow');

    await sendMessage(page, 'Login fails after the password reset.');
    await expect(page.getByLabel('Título', { exact: true })).toHaveValue(
      'Login fails after the password reset.',
    );
    await expect(chat).toContainText('Which steps reproduce the problem?');
    await expectNoSideScroll(page);
    await capture(page, '55-ticket-chat-conversation-narrow');

    await page.getByRole('button', { name: 'Ocultar el asistente', exact: true }).click();
    await expect(chat).toBeHidden();
  } finally {
    await apiAssistantOff(request, admin);
  }
});

/** A connection of the stand-in with the Anthropic profile, chosen as the assistant's: the setup of the flows below. */
async function setUpAnthropic(
  request: APIRequestContext,
  admin: string,
  label: string,
  suffix: string,
): Promise<void> {
  const connection = await apiStandInConnection(
    request,
    admin,
    'anthropic',
    label,
    `stand-in-key-anthropic-${suffix}`,
  );
  await apiSaveAssistant(request, admin, {
    connection_id: connection.id,
    model: 'claude-haiku-5-5',
    effort: 'high',
    allow_training: false,
  });
}

test('a link in the answer is plain text with its address, and nothing in the answer can be followed', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  await setUpAnthropic(request, admin, `Anthropic enlaces ${suffix}`, suffix);
  try {
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await openNewTicket(page);
    const chat = page.locator(CHAT);
    await sendMessage(page, 'The reports page is blank.');
    await sendMessage(page, 'LINKS: answer me with the links.');

    // The link's text and its address are written out as text; the answer holds no link to follow (milestone M5-0A, item 11).
    await expect(chat).toContainText('the Taskel portal (https://portal.example.test/login)');
    await expect(chat).toContainText('or https://help.example.test/faq');
    await expect(chat.locator('[data-bubble="assistant"] a')).toHaveCount(0);
    await expect(chat.locator('a[href*="example.test"]')).toHaveCount(0);
  } finally {
    await apiAssistantOff(request, admin);
  }
});

test('the mark around a field the assistant wrote leaves room for its label, and the field does not move', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  await setUpAnthropic(request, admin, `Anthropic marca ${suffix}`, suffix);
  try {
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await openNewTicket(page);
    const title = page.getByLabel('Título', { exact: true });
    const label = page.locator('label[for="ticket-title"]');
    const before = await pagePosition(label);
    await sendMessage(page, 'The export button does nothing on the reports page.');
    await expect(title).toHaveValue('The export button does nothing on the reports page.');

    // The field is ringed while the assistant's mark shows: the label sits inside the ring, with room, and nothing has moved.
    const block = title.locator('xpath=..');
    await expect(block).toHaveClass(/ring-2/);
    const marked = await pagePosition(block);
    const after = await pagePosition(label);
    expect(
      after.x - marked.x,
      'the label starts inside the ring, with room',
    ).toBeGreaterThanOrEqual(7.5);
    expect(after.y - marked.y, 'the label starts below the top of the ring').toBeGreaterThanOrEqual(
      7.5,
    );
    expect(Math.abs(after.x - before.x), 'the mark moves nothing across').toBeLessThan(1);
    expect(Math.abs(after.y - before.y), 'the mark moves nothing down').toBeLessThan(1);
    await capture(page, '64-ticket-field-marked');
  } finally {
    await apiAssistantOff(request, admin);
  }
});

test('an answer of two model turns is one bubble, while it streams and after it ends', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  await setUpAnthropic(request, admin, `Anthropic dos turnos ${suffix}`, suffix);
  try {
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await openNewTicket(page);
    const chat = page.locator(CHAT);
    const bubbles = chat.locator('[data-bubble="assistant"]');
    // The first answer says a sentence, calls the tool and then asks a question: two model turns with text, one answer.
    const first = 'PREFACE: the export button does nothing on the reports page.';
    await sendMessage(page, first);
    await expect(page.getByLabel('Título', { exact: true })).toHaveValue(first);
    await expect(bubbles).toHaveCount(1);
    await expect(bubbles).toContainText('Voy a anotar el ticket.');
    await expect(bubbles).toContainText('Which steps reproduce the problem?');

    // Stored, the answer is still one bubble: the server keeps one message per model turn, and the chat joins them.
    await page.reload();
    await expect(chat).toContainText('Which steps reproduce the problem?');
    await expect(bubbles).toHaveCount(1);
    await expect(bubbles).toContainText('Voy a anotar el ticket.');
  } finally {
    await apiAssistantOff(request, admin);
  }
});

test('a spent daily share is said in the chat, in both languages, and the box opens when the status says so', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  await setUpAnthropic(request, admin, `Anthropic cuota ${suffix}`, suffix);
  const spent = 'Has agotado tu parte diaria del asistente. Vuelve a intentarlo más tarde.';
  const input = page.getByLabel('Tu mensaje', { exact: true });
  try {
    // The client administrator of Acme has AI consent. The stand-in reports 500,000 input tokens for the answer to SPEND, which
    // spends this user's daily share (400,000 tokens by default).
    await signIn(page, SEED.acmeAdmin.email, seedPassword());
    await openNewTicket(page);
    const chat = page.locator(CHAT);
    await sendMessage(page, 'Login fails after the password reset.');
    await sendMessage(page, 'SPEND: the chart on the dashboard is empty.');

    // The status of the reload says the share is spent: the conversation stays, the chat says so and the box is shut.
    await page.reload();
    await expect(chat).toContainText(spent);
    await expect(chat).toContainText('Which steps reproduce the problem?');
    await expect(input).toBeDisabled();
    await expect(page.getByRole('button', { name: 'Enviar mensaje', exact: true })).toBeDisabled();
    await expect(chat.getByRole('alert')).toHaveCount(0);
    await capture(page, '62-ticket-chat-share-spent');

    // The same sentence in English: the page language changes from the user menu, and is set back at the end.
    await page.getByRole('button', { name: 'Cuenta y preferencias', exact: true }).click();
    await page.getByRole('menuitemradio', { name: 'English', exact: true }).click();
    await expect(chat).toContainText(
      'You have used up your daily share of the assistant. Try again later.',
    );
    await page.getByRole('button', { name: 'Account and preferences', exact: true }).click();
    await page.getByRole('menuitemradio', { name: 'Español', exact: true }).click();
    await expect(chat).toContainText(spent);

    // A status that says the assistant is available again opens the box, with no other step.
    await page.route('**/api/v1/assistant/status', async (route) => {
      const response = await route.fetch();
      const body = (await response.json()) as AssistantStatusDto;
      await route.fulfill({
        response,
        json: { ...body, available: true, reason: null, provider: 'anthropic' },
      });
    });
    await page.reload();
    await expect(input).toBeEnabled();
    await expect(chat).not.toContainText(spent);
    await page.unroute('**/api/v1/assistant/status');
  } finally {
    await apiAssistantOff(request, admin);
  }
});

test('a conversation on Gemini fills the form, names Google and says that it may train its models', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const gemini = await apiStandInConnection(
    request,
    admin,
    'gemini',
    `Gemini asistente ${suffix}`,
    `stand-in-key-gemini-${suffix}`,
  );
  // Every Gemini model trains on the content (its free tier), so the switch is on.
  await apiSaveAssistant(request, admin, {
    connection_id: gemini.id,
    model: 'gemini-3.8-flash',
    effort: 'high',
    allow_training: true,
  });
  try {
    await signIn(page, SEED.acmeUser.email, seedPassword());
    await openNewTicket(page);
    const chat = page.locator(CHAT);
    await expect(chat).toContainText('Este asistente es una IA de Google.');
    await expect(chat).toContainText(
      'Con este modelo, lo que escribas puede usarse para entrenar a los modelos de Google.',
    );

    // The first message goes over Chat Completions: the tool call fills the form, and the question after it streams in.
    const asked = (await standInRequestedModels()).length;
    const first = 'The invoice PDF is blank when I download it.';
    await sendMessage(page, first);
    await expect(page.getByLabel('Título', { exact: true })).toHaveValue(first);
    await expect(page.getByLabel('Descripción', { exact: true })).toHaveValue(first);
    await expect(chat).toContainText('El asistente ha escrito: Título, Descripción.');
    await expect(chat).toContainText('Which steps reproduce the problem?');
    expect(await askedModelsSince(asked)).toEqual(['gemini-3.8-flash']);

    // The next message carries the stored call back to the model, and its answer arrives as well.
    await sendMessage(page, 'It happens in Chrome 150 on Windows 11.');
    await expect(chat).toContainText('Thank you, I have noted it.');
  } finally {
    await apiAssistantOff(request, admin);
  }
});
