import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import {
  AssistantChat,
  initialChatState,
  turnsOf,
  type ChatEvent,
  type ChatFailure,
  type ChatForm,
  type ChatMessage,
  type ChatState,
  type ChatStore,
  type ChatTransport,
} from './chat.ts';
import type { AssistantDraft, AssistantSessionDto, SendAssistantMessage } from '@/types/api';

// The conversation of the new-ticket page (docs/milestones/M6-assistant.md, "Rules of the assistant" and App), run against a
// scripted server, a fake form and a memory store. Every failure and limit must name its own sentence.

const EMPTY_DRAFT: AssistantDraft = {
  kind: null,
  priority: null,
  project: null,
  title: null,
  description: null,
  steps_to_reproduce: null,
  expected_behavior: null,
  actual_behavior: null,
  environment: null,
};

/** A session as the server answers it. */
function session(overrides: Partial<AssistantSessionDto> = {}): AssistantSessionDto {
  return {
    id: 's1',
    status: 'open',
    draft: EMPTY_DRAFT,
    provider: 'meta',
    trains_on_content: false,
    transcript: [],
    transcript_truncated: false,
    user_messages: 0,
    max_turns: 30,
    ticket_key: null,
    ...overrides,
  };
}

/** A refusal of the server. */
function refusal(
  status: number,
  code: string,
  fields: Record<string, string> = {},
  retryAfter: number | null = null,
): ChatFailure {
  return { status, code, fields, retryAfter };
}

const text = (piece: string): ChatEvent => ({
  event: 'text',
  data: JSON.stringify({ text: piece }),
});

const draftEvent = (draft: Partial<AssistantDraft>, changed: string[]): ChatEvent => ({
  event: 'draft',
  data: JSON.stringify({
    draft: { ...EMPTY_DRAFT, ...draft },
    changed,
    missing_required: [],
    missing_recommended: [],
  }),
});

const doneEvent = (id: string, answer: string, turnsLeft: number): ChatEvent => ({
  event: 'done',
  data: JSON.stringify({
    message: { id, text: answer },
    turns_left: turnsLeft,
    messages_left: 39,
  }),
});

const errorEvent = (code: string, retryable: boolean): ChatEvent => ({
  event: 'error',
  data: JSON.stringify({ code, message: 'A sentence of the server.', retryable }),
});

/** One answer of the scripted server. */
type Reply =
  | { kind: 'events'; events: ChatEvent[] }
  | { kind: 'refuse'; failure: ChatFailure }
  | { kind: 'drop'; error: Error }
  | { kind: 'hold'; gate: Promise<void>; events: ChatEvent[] };

/** A server that answers from a script, and keeps what it was sent. */
class ScriptedServer implements ChatTransport {
  readonly sessions = new Map<string, AssistantSessionDto>();
  readonly opened: AssistantDraft[] = [];
  readonly sent: { id: string; body: SendAssistantMessage }[] = [];
  readonly replies: Reply[] = [];
  openRefusal: ChatFailure | null = null;

  async open(draft: AssistantDraft): Promise<AssistantSessionDto> {
    this.opened.push(draft);
    if (this.openRefusal !== null) {
      throw this.openRefusal;
    }
    const created = session({ id: 's1', draft });
    // A conversation that a test scripted (with its transcript) is kept as it is; the server stores the new one otherwise.
    if (!this.sessions.has(created.id)) {
      this.sessions.set(created.id, created);
    }
    return created;
  }

  async session(id: string): Promise<AssistantSessionDto> {
    const found = this.sessions.get(id);
    if (found === undefined) {
      throw refusal(404, 'not_found');
    }
    return found;
  }

  async send(
    id: string,
    body: SendAssistantMessage,
    signal: AbortSignal,
    onEvent: (event: ChatEvent) => void,
  ): Promise<void> {
    this.sent.push({ id, body });
    const reply = this.replies.shift();
    if (reply === undefined) {
      throw new Error('the test sent a message without a scripted answer');
    }
    if (reply.kind === 'refuse') {
      throw reply.failure;
    }
    if (reply.kind === 'drop') {
      throw reply.error;
    }
    if (reply.kind === 'hold') {
      await reply.gate;
    }
    for (const event of reply.events) {
      if (signal.aborted) {
        return;
      }
      onEvent(event);
    }
  }
}

/** A form that takes what the assistant writes, except the fields the person is typing in. */
class FakeForm implements ChatForm {
  values: AssistantDraft = { ...EMPTY_DRAFT, kind: 'bug', priority: 'medium' };
  readonly typing = new Set<string>();
  readonly restored: AssistantDraft[] = [];

  draft(): AssistantDraft {
    return { ...this.values };
  }

  apply(draft: AssistantDraft, changed: string[]): string[] {
    const written: string[] = [];
    const next: Record<string, unknown> = { ...this.values };
    for (const name of changed) {
      if (this.typing.has(name)) {
        continue;
      }
      next[name] = draft[name as keyof AssistantDraft];
      written.push(name);
    }
    this.values = next as AssistantDraft;
    return written;
  }

  restore(draft: AssistantDraft): void {
    this.restored.push(draft);
  }
}

/** A store that keeps the session id in memory. */
class MemoryStore implements ChatStore {
  value: string | null;

  constructor(value: string | null = null) {
    this.value = value;
  }

  read(): string | null {
    return this.value;
  }

  write(sessionId: string | null): void {
    this.value = sessionId;
  }
}

interface Setup {
  chat: AssistantChat;
  server: ScriptedServer;
  form: FakeForm;
  store: MemoryStore;
  unavailableCalls: { count: number };
}

/** A chat over the fakes. `stored` is the session id the browser keeps; `highlightMs` shortens the mark of the changed fields. */
function setup(
  options: {
    stored?: string | null;
    highlightMs?: number;
    checkDraft?: (draft: AssistantDraft) => ChatMessage | null;
  } = {},
): Setup {
  const server = new ScriptedServer();
  const form = new FakeForm();
  const store = new MemoryStore(options.stored ?? null);
  const unavailableCalls = { count: 0 };
  const chat = new AssistantChat(
    {
      transport: server,
      form,
      store,
      checkDraft: options.checkDraft ?? (() => null),
      onUnavailable: () => {
        unavailableCalls.count += 1;
      },
    },
    options.highlightMs ?? 2500,
  );
  return { chat, server, form, store, unavailableCalls };
}

/** Types into the box and sends it. */
async function say(chat: AssistantChat, message: string): Promise<void> {
  chat.setInput(message);
  await chat.send();
}

/** Every state the chat passes through, in order. */
function recordStates(chat: AssistantChat): ChatState[] {
  const states: ChatState[] = [];
  chat.subscribe(() => states.push(chat.getState()));
  return states;
}

describe('a message', () => {
  test('opens the conversation, streams the answer, writes the draft and stores the turns', async () => {
    const { chat, server, form, store } = setup();
    chat.configure({ messageMaxChars: 4000 });
    server.replies.push({
      kind: 'events',
      events: [
        text('Hola'),
        text(', ¿qué ocurre?'),
        draftEvent({ title: 'Export fails' }, ['title']),
        doneEvent('m1', 'Hola, ¿qué ocurre?', 29),
      ],
    });
    server.sessions.set(
      's1',
      session({
        transcript: [
          { id: 'u1', role: 'user', text: 'Quiero exportar' },
          { id: 'm1', role: 'assistant', text: 'Hola, ¿qué ocurre?' },
        ],
        user_messages: 1,
      }),
    );
    await chat.start();
    const states = recordStates(chat);

    await say(chat, 'Quiero exportar');
    chat.dispose();

    assert.equal(server.opened.length, 1, 'the first message opens the conversation');
    assert.equal(server.opened[0].kind, 'bug', 'with the draft of the form');
    assert.equal(server.sent.length, 1);
    assert.equal(server.sent[0].id, 's1');
    assert.equal(server.sent[0].body.text, 'Quiero exportar');
    assert.equal(form.values.title, 'Export fails');
    assert.ok(
      states.some((state) => state.answer === 'Hola'),
      'the first piece is shown',
    );
    assert.ok(
      states.some((state) => state.answer === 'Hola, ¿qué ocurre?'),
      'the answer grows',
    );
    const after = chat.getState();
    assert.equal(after.answer, null);
    assert.equal(after.sending, false);
    assert.equal(after.input, '');
    assert.equal(after.error, null);
    assert.deepEqual(
      after.turns.map((turn) => [turn.role, turn.text]),
      [
        ['user', 'Quiero exportar'],
        ['assistant', 'Hola, ¿qué ocurre?'],
      ],
    );
    assert.equal(after.turnsLeft, 29);
    assert.deepEqual(after.changed, ['title']);
    assert.equal(chat.ticketSessionId(), 's1', 'a ticket made now is linked to the conversation');
    assert.equal(store.value, 's1', 'the browser keeps the conversation');
  });

  test('stores nothing and keeps its text in the box when the answer fails', async () => {
    const { chat, server } = setup();
    await chat.start();
    server.replies.push({
      kind: 'events',
      events: [text('Parcial'), errorEvent('busy', true)],
    });
    await say(chat, 'Mi texto');

    const state = chat.getState();
    assert.equal(state.error?.key, 'assistant.errorBusy');
    assert.equal(state.error?.retryable, true);
    assert.equal(state.input, 'Mi texto', 'the text stays for another try');
    assert.deepEqual(state.turns, []);
    assert.equal(state.answer, null);
    assert.equal(state.sending, false);
  });

  test('a stream that ends without an answer says the answer was cut off', async () => {
    const { chat, server } = setup();
    await chat.start();
    server.replies.push({ kind: 'events', events: [text('Hola')] });
    await say(chat, 'Hola');
    assert.equal(chat.getState().error?.key, 'assistant.errorInterrupted');
  });

  test('a stream that cannot be read is an interrupted answer, not a crash', async () => {
    const { chat, server } = setup();
    await chat.start();
    server.replies.push({ kind: 'drop', error: new TypeError('network error') });
    await say(chat, 'Hola');
    const state = chat.getState();
    assert.equal(state.error?.key, 'assistant.errorInterrupted');
    assert.equal(state.input, 'Hola');
  });

  test('is refused before any request when the box is empty or the text is over the limit', async () => {
    const { chat, server } = setup();
    await chat.start();
    chat.configure({ messageMaxChars: 5 });

    await say(chat, '   ');
    assert.equal(chat.getState().error?.key, 'assistant.errorTextEmpty');

    await say(chat, 'abcdef');
    assert.deepEqual(chat.getState().error, {
      key: 'assistant.errorTextTooLong',
      vars: { max: 5 },
    });
    assert.equal(server.opened.length, 0);
    assert.equal(server.sent.length, 0);
  });

  test('is refused before any request when the page refuses the draft', async () => {
    const { chat, server } = setup({
      checkDraft: () => ({ key: 'assistant.errorDraftTooLong' }),
    });
    await chat.start();
    await say(chat, 'Hola');
    assert.equal(chat.getState().error?.key, 'assistant.errorDraftTooLong');
    assert.equal(server.opened.length, 0);
  });

  test('a second message while one runs is not sent', async () => {
    const { chat, server } = setup();
    await chat.start();
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    server.replies.push({ kind: 'hold', gate, events: [doneEvent('m1', 'Ok', 29)] });
    chat.setInput('Primero');
    const first = chat.send();
    await chat.send();
    release();
    await first;
    assert.equal(server.sent.length, 1, 'only the first message reached the server');
  });

  test('is not sent before the conversation is restored', async () => {
    const { chat, server } = setup();
    await say(chat, 'Hola');
    assert.equal(server.opened.length, 0);
    assert.equal(server.sent.length, 0);
  });
});

describe('the failures of a message', () => {
  test('a rate limit says in how many minutes the next message can go', async () => {
    const { chat, server } = setup();
    await chat.start();
    server.replies.push({ kind: 'refuse', failure: refusal(429, 'rate_limited', {}, 90) });
    await say(chat, 'Hola');
    assert.deepEqual(chat.getState().error, {
      key: 'assistant.errorRateLimited',
      vars: { count: 2 },
      count: 2,
      retryable: true,
    });
    assert.equal(chat.getState().input, 'Hola');
  });

  test('a refused draft field is named as a draft problem, and a refused text as a text problem', async () => {
    const { chat, server } = setup();
    await chat.start();
    server.replies.push({ kind: 'refuse', failure: refusal(422, 'validation', { title: 'x' }) });
    await say(chat, 'Hola');
    assert.equal(chat.getState().error?.key, 'assistant.errorDraftInvalid');

    server.replies.push({ kind: 'refuse', failure: refusal(422, 'validation', { text: 'x' }) });
    await say(chat, 'Hola');
    assert.equal(chat.getState().error?.key, 'assistant.errorTextTooLong');
  });

  test('a conflict of a conversation that made its ticket says so, and starts nothing', async () => {
    const { chat, server, store } = setup({ stored: 's1' });
    server.sessions.set(
      's1',
      session({ transcript: [{ id: 'm1', role: 'assistant', text: 'Hola' }] }),
    );
    await chat.start();
    server.sessions.set('s1', session({ status: 'submitted', ticket_key: 'TK-1010' }));
    server.replies.push({ kind: 'refuse', failure: refusal(409, 'conflict') });
    await say(chat, 'Otra vez');
    assert.equal(chat.getState().error?.key, 'assistant.errorSessionSubmitted');
    assert.equal(chat.getState().turnsLeft, null);
    assert.equal(store.value, null, 'the stored id is forgotten');
  });

  test('a conflict of a closed conversation says so and forgets it', async () => {
    const { chat, server, store } = setup({ stored: 's1' });
    server.sessions.set('s1', session());
    await chat.start();
    server.sessions.set('s1', session({ status: 'closed' }));
    server.replies.push({ kind: 'refuse', failure: refusal(409, 'conflict') });
    await say(chat, 'Otra vez');
    assert.equal(chat.getState().error?.key, 'assistant.errorSessionClosed');
    assert.equal(store.value, null);
  });

  test('a conversation at its message limit closes the box, and sends nothing', async () => {
    const { chat, server } = setup({ stored: 's1' });
    server.sessions.set('s1', session({ user_messages: 30, max_turns: 30 }));
    await chat.start();
    assert.equal(chat.getState().turnsLeft, 0);
    chat.setInput('Una más');
    await chat.send();
    assert.equal(server.sent.length, 0);
    assert.equal(chat.getState().input, 'Una más', 'the text stays in the box');
  });

  test('a message that meets the limit on the server says so, and keeps the conversation', async () => {
    const { chat, server } = setup({ stored: 's1' });
    server.sessions.set('s1', session({ user_messages: 29, max_turns: 30 }));
    await chat.start();
    assert.equal(chat.getState().turnsLeft, 1);
    server.sessions.set('s1', session({ user_messages: 30, max_turns: 30 }));
    server.replies.push({ kind: 'refuse', failure: refusal(409, 'conflict') });
    await say(chat, 'Una más');
    assert.equal(chat.getState().turnsLeft, 0);
    assert.equal(chat.getState().error, null);
    assert.equal(chat.ticketSessionId(), null, 'nothing was stored, so nothing was touched');
  });

  test('any other conflict says the assistant cannot answer now, and asks the page for its status', async () => {
    const { chat, server, unavailableCalls } = setup();
    await chat.start();
    server.openRefusal = refusal(409, 'conflict');
    await say(chat, 'Hola');
    assert.equal(chat.getState().error?.key, 'assistant.errorConflict');
    assert.equal(unavailableCalls.count, 1);
  });

  test('a conversation the server does not have is forgotten, and the next message opens a new one', async () => {
    const { chat, server, store } = setup({ stored: 's1' });
    server.sessions.set('s1', session());
    await chat.start();
    server.sessions.delete('s1');
    server.replies.push({ kind: 'refuse', failure: refusal(404, 'not_found') });
    await say(chat, 'Hola');
    assert.equal(chat.getState().error?.key, 'assistant.errorSessionGone');
    assert.equal(chat.getState().input, 'Hola', 'the text stays in the box');
    assert.deepEqual(chat.getState().turns, []);
    assert.equal(store.value, null);
  });

  test('a forbidden answer makes the assistant unavailable for this person', async () => {
    const { chat, server, unavailableCalls } = setup();
    await chat.start();
    server.openRefusal = refusal(403, 'forbidden');
    await say(chat, 'Hola');
    const state = chat.getState();
    assert.equal(state.error?.key, 'assistant.errorForbidden');
    assert.equal(state.unavailable, true);
    assert.equal(unavailableCalls.count, 1);
  });

  test('an answer that says the assistant is not available marks it unavailable', async () => {
    const { chat, server, unavailableCalls } = setup();
    await chat.start();
    server.replies.push({ kind: 'events', events: [errorEvent('not_available', false)] });
    await say(chat, 'Hola');
    assert.equal(chat.getState().error?.key, 'assistant.errorNotAvailable');
    assert.equal(chat.getState().unavailable, true);
    assert.equal(unavailableCalls.count, 1);
  });

  test('a conversation that the stream reports as closed is forgotten', async () => {
    const { chat, server, store } = setup();
    await chat.start();
    server.replies.push({
      kind: 'events',
      events: [draftEvent({}, []), errorEvent('closed', false)],
    });
    await say(chat, 'Hola');
    assert.equal(chat.getState().error?.key, 'assistant.errorSessionClosed');
    assert.equal(store.value, null);
  });

  test('each exchange code has its sentence, and an unknown code falls back to the internal one', async () => {
    const codes: Array<[string, string]> = [
      ['max_tokens', 'assistant.errorMaxTokens'],
      ['refusal', 'assistant.errorRefusal'],
      ['tool_limit', 'assistant.errorToolLimit'],
      ['unexpected_stop', 'assistant.errorUnexpected'],
      ['timeout', 'assistant.errorTimeout'],
      ['provider_refused', 'assistant.errorProviderRefused'],
      ['model_unknown', 'assistant.errorModelUnknown'],
      ['something_new', 'assistant.errorInternal'],
    ];
    for (const [code, key] of codes) {
      const { chat, server } = setup();
      await chat.start();
      server.replies.push({ kind: 'events', events: [errorEvent(code, false)] });
      await say(chat, 'Hola');
      assert.equal(chat.getState().error?.key, key, code);
    }
  });
});

describe('a conversation that survives a reload', () => {
  test('restores its turns, its limit and its draft', async () => {
    const { chat, server, form, store } = setup({ stored: 's1' });
    server.sessions.set(
      's1',
      session({
        draft: { ...EMPTY_DRAFT, kind: 'question', title: 'Stored title' },
        transcript: [
          { id: 'u1', role: 'user', text: 'Quiero preguntar' },
          { id: 'm1', role: 'assistant', text: '¿Sobre qué?' },
        ],
        user_messages: 2,
        max_turns: 30,
      }),
    );
    await chat.start();

    const state = chat.getState();
    assert.equal(state.ready, true);
    assert.equal(state.turns.length, 2);
    assert.equal(state.turnsLeft, 28);
    assert.equal(form.restored.length, 1);
    assert.equal(chat.ticketSessionId(), 's1', 'the assistant wrote in this conversation');
    assert.equal(store.value, 's1');
  });

  test('forgets a stored conversation that is closed, or that the server does not know', async () => {
    const closed = setup({ stored: 's1' });
    closed.server.sessions.set('s1', session({ status: 'closed' }));
    await closed.chat.start();
    assert.equal(closed.store.value, null);
    assert.equal(closed.chat.getState().ready, true);

    const unknown = setup({ stored: 'gone' });
    await unknown.chat.start();
    assert.equal(unknown.store.value, null);
    assert.equal(unknown.chat.getState().ready, true);
  });

  test('keeps the stored id when the server cannot be reached, so that the next visit finds it', async () => {
    const { chat, server, store } = setup({ stored: 's1' });
    const broken = server.session.bind(server);
    server.session = async () => {
      throw refusal(0, 'unreachable');
    };
    await chat.start();
    assert.equal(store.value, 's1');
    assert.equal(chat.getState().ready, true);
    server.session = broken;
  });

  test('a conversation with no answer of the assistant does not link a ticket', async () => {
    const { chat, server } = setup();
    await chat.start();
    server.replies.push({ kind: 'events', events: [errorEvent('busy', true)] });
    await say(chat, 'Hola');
    assert.equal(chat.ticketSessionId(), null);
  });
});

describe('the draft that the assistant writes', () => {
  test('leaves the field the person is typing in as it is', async () => {
    const { chat, server, form } = setup();
    await chat.start();
    form.typing.add('title');
    server.replies.push({
      kind: 'events',
      events: [
        draftEvent({ title: 'Assistant title', kind: 'question' }, ['title', 'kind']),
        doneEvent('m1', 'Listo', 29),
      ],
    });
    await say(chat, 'Quiero preguntar');
    assert.equal(form.values.title, null, 'the typed field is not overwritten');
    assert.equal(form.values.kind, 'question');
    assert.deepEqual(chat.getState().changed, ['kind']);
    chat.dispose();
  });

  test('marks the changed fields for a moment', async () => {
    const { chat, server } = setup({ highlightMs: 10 });
    await chat.start();
    server.replies.push({
      kind: 'events',
      events: [draftEvent({ title: 'Export' }, ['title']), doneEvent('m1', 'Listo', 29)],
    });
    await say(chat, 'Exporta');
    assert.deepEqual(chat.getState().changed, ['title']);
    await new Promise((resolve) => setTimeout(resolve, 60));
    assert.deepEqual(chat.getState().changed, []);
    chat.dispose();
  });
});

describe('the actions of the conversation', () => {
  test('starting over forgets the turns and the stored id, empties the box and keeps the form', async () => {
    const { chat, server, form, store } = setup({ stored: 's1' });
    server.sessions.set(
      's1',
      session({ transcript: [{ id: 'm1', role: 'assistant', text: 'Hola' }], user_messages: 1 }),
    );
    await chat.start();
    form.values = { ...form.values, title: 'Keep me' };
    chat.setInput('Borrar');

    chat.startOver();

    const state = chat.getState();
    assert.deepEqual(state.turns, []);
    assert.equal(state.turnsLeft, null);
    assert.equal(state.input, '');
    assert.equal(store.value, null);
    assert.equal(chat.ticketSessionId(), null);
    assert.equal(form.values.title, 'Keep me', 'the form keeps what it holds');
  });

  test('starting over stops an answer in progress, and that answer changes nothing', async () => {
    const { chat, server, store } = setup();
    await chat.start();
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    server.replies.push({
      kind: 'hold',
      gate,
      events: [text('Tarde'), doneEvent('m1', 'Tarde', 29)],
    });
    chat.setInput('Hola');
    const running = chat.send();
    chat.startOver();
    release();
    await running;
    const state = chat.getState();
    assert.deepEqual(state.turns, []);
    assert.equal(state.error, null, 'an answer that was stopped says nothing');
    assert.equal(store.value, null);
  });

  test('a ticket made from the conversation ends it', async () => {
    const { chat, server, store } = setup();
    await chat.start();
    server.replies.push({ kind: 'events', events: [doneEvent('m1', 'Listo', 29)] });
    await say(chat, 'Hola');
    assert.equal(chat.ticketSessionId(), 's1');
    chat.reset();
    assert.equal(chat.ticketSessionId(), null);
    assert.equal(store.value, null);
  });

  test('stopping the page ends the answer and the timers', async () => {
    const { chat, server } = setup({ highlightMs: 5 });
    await chat.start();
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    server.replies.push({ kind: 'hold', gate, events: [text('Nada')] });
    chat.setInput('Hola');
    const running = chat.send();
    chat.dispose();
    release();
    await running;
    assert.equal(chat.getState().error, null);
  });
});

describe('the notice of a conversation', () => {
  test('follows the provider and the training mark the conversation opened with, not the settings of now', async () => {
    const { chat, server } = setup({ stored: 's1' });
    server.sessions.set('s1', session({ provider: 'meta', trains_on_content: true }));
    await chat.start();
    assert.deepEqual(chat.getState().notice, { provider: 'meta', trainsOnContent: true });
  });

  test('is none before a conversation is open, and a new conversation takes its notice from the server', async () => {
    const { chat, server } = setup({ stored: 's1' });
    server.sessions.set('s1', session({ provider: 'anthropic', trains_on_content: false }));
    assert.equal(chat.getState().notice, null, 'nothing is open yet');
    await chat.start();
    assert.deepEqual(chat.getState().notice, { provider: 'anthropic', trainsOnContent: false });
    chat.startOver();
    assert.equal(chat.getState().notice, null, 'starting over leaves no notice behind');
  });
});

describe('one answer, one bubble (milestone M5-0A, item 13)', () => {
  test('the stored turns of one answer are one bubble, with the text the server stores', () => {
    const transcript: AssistantSessionDto['transcript'] = [
      { id: 'u1', role: 'user', text: 'Hola' },
      { id: 'a1', role: 'assistant', text: 'Uno' },
      { id: 'a2', role: 'assistant', text: 'Dos' },
      { id: 'u2', role: 'user', text: 'Sí' },
      { id: 'a3', role: 'assistant', text: 'Tres' },
    ];
    assert.deepEqual(turnsOf(transcript), [
      { id: 'u1', role: 'user', text: 'Hola' },
      { id: 'a2', role: 'assistant', text: 'Uno\n\nDos' },
      { id: 'u2', role: 'user', text: 'Sí' },
      { id: 'a3', role: 'assistant', text: 'Tres' },
    ]);
  });

  test('an answer with two model turns streams as one bubble, and ends as the same bubble', async () => {
    const { chat, server } = setup({ stored: 's1' });
    server.sessions.set('s1', session());
    await chat.start();
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    server.replies.push({
      kind: 'hold',
      gate,
      events: [
        text('Voy a anotar el ticket.'),
        draftEvent({ title: 'Export' }, ['title']),
        text('Which steps?'),
        doneEvent('m2', 'Voy a anotar el ticket.\n\nWhich steps?', 29),
      ],
    });
    const states = recordStates(chat);
    const running = say(chat, 'Quiero exportar');
    // The server stores both model turns: the transcript the answer ends with holds two assistant messages.
    server.sessions.set(
      's1',
      session({
        transcript: [
          { id: 'u1', role: 'user', text: 'Quiero exportar' },
          { id: 'm1', role: 'assistant', text: 'Voy a anotar el ticket.' },
          { id: 'm2', role: 'assistant', text: 'Which steps?' },
        ],
        user_messages: 1,
      }),
    );
    release();
    await running;
    chat.dispose();

    for (const state of states) {
      const bubbles =
        state.turns.filter((turn) => turn.role === 'assistant').length +
        (state.answer === null ? 0 : 1);
      assert.ok(bubbles <= 1, `one answer shows as one bubble, saw ${bubbles}`);
    }
    assert.ok(
      states.some((state) => state.answer === 'Voy a anotar el ticket.\n\nWhich steps?'),
      'the streamed answer joins its model turns as the server does',
    );
    const after = chat.getState();
    assert.equal(after.answer, null);
    assert.deepEqual(
      after.turns.map((turn) => [turn.id, turn.role, turn.text]),
      [
        ['u1', 'user', 'Quiero exportar'],
        ['m2', 'assistant', 'Voy a anotar el ticket.\n\nWhich steps?'],
      ],
    );
  });
});

describe('a spent daily share (milestone M5-0A, item 14)', () => {
  test('is said in the chat, sends nothing, and opens again when a status says so', async () => {
    const { chat, server } = setup();
    await chat.start();
    chat.setStatus({ available: false, shareSpent: true });
    assert.equal(chat.getState().shareSpent, true);

    await say(chat, 'Hola');
    assert.equal(server.opened.length, 0, 'nothing is sent while the share is spent');
    assert.equal(server.sent.length, 0);
    assert.equal(chat.getState().input, 'Hola', 'the text stays in the box');

    chat.setStatus({ available: true, shareSpent: false });
    assert.equal(chat.getState().shareSpent, false);
    server.replies.push({ kind: 'events', events: [doneEvent('m1', 'Listo', 29)] });
    await say(chat, 'Hola');
    assert.equal(server.sent.length, 1, 'the box takes a message again');
    chat.dispose();
  });

  test('a status that says available again opens the box that a refusal of the server shut', async () => {
    const { chat, server, unavailableCalls } = setup();
    await chat.start();
    server.replies.push({ kind: 'events', events: [errorEvent('not_available', false)] });
    await say(chat, 'Hola');
    assert.equal(chat.getState().unavailable, true);
    assert.equal(unavailableCalls.count, 1);

    chat.setStatus({ available: true, shareSpent: false });
    const state = chat.getState();
    assert.equal(state.unavailable, false);
    assert.equal(state.error, null, 'the refusal sentence goes with the refusal');

    server.replies.push({ kind: 'events', events: [doneEvent('m1', 'Listo', 29)] });
    await say(chat, 'Hola');
    assert.equal(server.sent.length, 2);
  });
});

describe('the state of a new conversation', () => {
  test('is empty and waits for the restore', () => {
    const state = initialChatState();
    assert.equal(state.ready, false);
    assert.equal(state.turnsLeft, null);
    assert.deepEqual(state.turns, []);
  });
});
