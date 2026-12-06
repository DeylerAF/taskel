// The conversation of the new-ticket page with the ticket assistant: what the chat shows, what it sends, and the sentence each
// failure and limit gets (docs/milestones/M6-assistant.md, "Rules of the assistant" and App). The network, the form and the
// browser storage come in as parameters (`hooks/use-assistant-chat.ts` gives the real ones), so the node tests drive the whole
// state machine with fakes. This module imports only types.
//
// What the rules say, in short: the form owns every field and the ticket; the assistant only writes the fields of the draft
// through the form; a field the person is typing in is never overwritten; a failed exchange stores nothing, so its text stays in
// the box for another try; and a conversation survives a reload through the session id kept in the browser.

import type { MessageKey } from '@/lib/i18n/i18n-provider';
import type {
  AssistantDraft,
  AssistantSessionDto,
  ModelProvider,
  SendAssistantMessage,
} from '@/types/api';

/** A failed request as the controller reads it: the status and the code of the answer (status 0 when no answer came). */
export interface ChatFailure {
  status: number;
  code: string;
  fields: Record<string, string>;
  retryAfter: number | null;
}

/** A sentence for the person: its message key, its variables, and the number it counts when it has a singular form. */
export interface ChatMessage {
  key: MessageKey;
  vars?: Record<string, string | number>;
  count?: number;
  retryable?: boolean;
}

export interface ChatTurn {
  id: string;
  role: 'user' | 'assistant';
  text: string;
}

/**
 * The provider and the training mark of the conversation, as its session holds them (milestone M6, security review). The notice of
 * the chat follows them: a conversation keeps the model it opened with, whatever the settings say now.
 */
export interface ChatNotice {
  provider: ModelProvider;
  trainsOnContent: boolean;
}

/** What the chat shows. A new object is made for each change, so a subscriber can compare states by identity. */
export interface ChatState {
  /** True once the conversation of the browser has been restored, or when there was none to restore. */
  ready: boolean;
  /** The provider and the training mark of the open conversation, or `null` when no conversation is open. */
  notice: ChatNotice | null;
  /** The text in the box: kept when a message fails, so the person can send it again. */
  input: string;
  /** The stored turns of the conversation, oldest first. */
  turns: ChatTurn[];
  /** The answer that is being written: `null` when no exchange runs, `''` while it has not started. */
  answer: string | null;
  sending: boolean;
  error: ChatMessage | null;
  /** The messages the conversation can still take, or `null` when it has none yet. */
  turnsLeft: number | null;
  /** The form fields the assistant has just written, marked for a moment. */
  changed: string[];
  /** True when the server says the assistant cannot answer this person now. */
  unavailable: boolean;
  /**
   * True when the status says that the caller's daily share of the assistant is spent (milestone M5-0A, item 14): the box is shut and
   * the chat says so, until a status says otherwise.
   */
  shareSpent: boolean;
}

/** One event of an answer, as the transport reads it from the stream. */
export interface ChatEvent {
  event: string;
  data: string;
}

/** The calls the chat makes. Each one rejects with a `ChatFailure` when the server refuses it, before any answer starts. */
export interface ChatTransport {
  open(draft: AssistantDraft): Promise<AssistantSessionDto>;
  session(id: string): Promise<AssistantSessionDto>;
  /**
   * Sends one message and calls `onEvent` for each event of the answer, in order, until the stream ends. It rejects when the
   * stream cannot be read, and it resolves when the stream ends, whether or not the answer completed.
   */
  send(
    id: string,
    body: SendAssistantMessage,
    signal: AbortSignal,
    onEvent: (event: ChatEvent) => void,
  ): Promise<void>;
}

/** The ticket form, as the conversation uses it. */
export interface ChatForm {
  /** The draft the form holds now. */
  draft(): AssistantDraft;
  /**
   * Writes the fields that a draft event changed into the form, and leaves alone a field the person is typing in. Returns the
   * names of the form fields it wrote.
   */
  apply(draft: AssistantDraft, changed: string[]): string[];
  /** Fills the form from the draft of a restored conversation. A field the person has written in stays as it is. */
  restore(draft: AssistantDraft): void;
}

/** The session id that the browser keeps, so that a reload finds the conversation again. */
export interface ChatStore {
  read(): string | null;
  write(sessionId: string | null): void;
}

export interface ChatOptions {
  transport: ChatTransport;
  form: ChatForm;
  store: ChatStore;
  /** Checks the draft before anything is sent: the sentence that refuses it, or null. */
  checkDraft(draft: AssistantDraft): ChatMessage | null;
  /** Called when the server says the assistant may no longer answer: the page asks its status again. */
  onUnavailable(): void;
}

/** How long a field the assistant wrote stays marked in the form, in milliseconds. */
export const HIGHLIGHT_MS = 2500;

/** The message limit of the server (`MAX_MESSAGE_CHARS`), used until the status says otherwise. */
const DEFAULT_MESSAGE_MAX_CHARS = 4000;

/** The sentence of each code that an exchange can end with (`ExchangeCode` of the server). `closed` is handled apart. */
const EXCHANGE_MESSAGES: Partial<Record<string, MessageKey>> = {
  busy: 'assistant.errorBusy',
  model_unknown: 'assistant.errorModelUnknown',
  provider_refused: 'assistant.errorProviderRefused',
  interrupted: 'assistant.errorInterrupted',
  timeout: 'assistant.errorTimeout',
  max_tokens: 'assistant.errorMaxTokens',
  refusal: 'assistant.errorRefusal',
  tool_limit: 'assistant.errorToolLimit',
  unexpected_stop: 'assistant.errorUnexpected',
  protocol: 'assistant.errorUnexpected',
  internal: 'assistant.errorInternal',
  too_long: 'assistant.errorTooLong',
};

/** The state of a conversation that has not started. */
export function initialChatState(): ChatState {
  return {
    ready: false,
    notice: null,
    input: '',
    turns: [],
    answer: null,
    sending: false,
    error: null,
    turnsLeft: null,
    changed: [],
    unavailable: false,
    shareSpent: false,
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** True when a thrown value is a failed request of the server (an `ApiError` has these fields). */
export function isChatFailure(error: unknown): error is ChatFailure {
  return isRecord(error) && typeof error.status === 'number' && typeof error.code === 'string';
}

function parseData(data: string): unknown {
  try {
    return JSON.parse(data) as unknown;
  } catch {
    return undefined;
  }
}

function charCount(text: string): number {
  return Array.from(text).length;
}

/**
 * The stored turns of a conversation, as the chat shows them. A model turn that calls the tool stores a message of its own, so one
 * answer can be several consecutive assistant messages. They are one bubble, as the answer streamed (milestone M5-0A, item 13): the
 * bubble takes the id of the last message, which is the id of the answer's `done`, and the texts joined by a blank line, which is how
 * the server joins the texts of an answer.
 */
export function turnsOf(transcript: AssistantSessionDto['transcript']): ChatTurn[] {
  const turns: ChatTurn[] = [];
  for (const item of transcript) {
    const last: ChatTurn | undefined = turns[turns.length - 1];
    if (item.role === 'assistant' && last !== undefined && last.role === 'assistant') {
      turns[turns.length - 1] = {
        id: item.id,
        role: 'assistant',
        text: `${last.text}\n\n${item.text}`,
      };
    } else {
      turns.push({ id: item.id, role: item.role, text: item.text });
    }
  }
  return turns;
}

/** What one answer reported, as its events arrive. */
interface Answer {
  done: { id: string; text: string; turnsLeft: number } | null;
  failed: { code: string; retryable: boolean } | null;
}

/** The conversation. One instance per page; the page subscribes to its states and calls its actions. */
export class AssistantChat {
  private state: ChatState = initialChatState();
  private readonly listeners = new Set<() => void>();
  private readonly options: ChatOptions;
  private sessionId: string | null = null;
  /** True when the assistant wrote a field or stored an answer in this conversation, so a ticket made now says so. */
  private touched = false;
  private started = false;
  private messageMaxChars = DEFAULT_MESSAGE_MAX_CHARS;
  private inFlight: AbortController | null = null;
  private highlightTimer: ReturnType<typeof setTimeout> | null = null;
  private localTurns = 0;
  private readonly highlightMs: number;
  /** True after a draft event, so that the next text, which belongs to a later model turn, starts a paragraph of its own. */
  private answerBreak = false;

  constructor(options: ChatOptions, highlightMs: number = HIGHLIGHT_MS) {
    this.options = options;
    this.highlightMs = highlightMs;
  }

  getState(): ChatState {
    return this.state;
  }

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  /** The longest message the chat takes, from the status of the server. */
  configure(settings: { messageMaxChars: number }): void {
    this.messageMaxChars = settings.messageMaxChars;
  }

  /**
   * What the status of the server says of the caller now (milestone M5-0A, item 14). A spent daily share shuts the box and the chat
   * says so. A status that says the assistant is available again opens the box, whatever an earlier refusal said, so the box is
   * usable again when the status says so.
   */
  setStatus(status: { available: boolean; shareSpent: boolean }): void {
    if (status.shareSpent) {
      this.set({ shareSpent: true });
      return;
    }
    const current = this.state;
    if (!current.shareSpent && !(status.available && current.unavailable)) {
      return;
    }
    this.set({
      shareSpent: false,
      unavailable: status.available ? false : current.unavailable,
      error: current.error?.key === 'assistant.errorNotAvailable' ? null : current.error,
    });
  }

  /** Restores the conversation kept in the browser, if the server still has it open. Runs once. */
  async start(): Promise<void> {
    if (this.started) {
      return;
    }
    this.started = true;
    const stored = this.options.store.read();
    if (stored !== null && stored !== '') {
      try {
        const session = await this.options.transport.session(stored);
        if (session.status === 'open') {
          this.options.form.restore(session.draft);
          this.adopt(session);
        } else {
          this.options.store.write(null);
        }
      } catch (error) {
        // Only a conversation that the server does not have is forgotten. Another failure keeps it for the next visit.
        if (isChatFailure(error) && error.status === 404) {
          this.options.store.write(null);
        }
      }
    }
    this.set({ ready: true });
  }

  setInput(text: string): void {
    this.set({ input: text });
  }

  /**
   * Sends the text of the box with the draft of the form. The first message opens the conversation. The answer streams into
   * `answer`; when it completes, the stored turns replace the list and the box is emptied. A failed message stores nothing and
   * keeps its text in the box.
   */
  async send(): Promise<void> {
    const current = this.state;
    if (
      current.sending ||
      !current.ready ||
      current.unavailable ||
      current.shareSpent ||
      current.turnsLeft === 0
    ) {
      return;
    }
    const text = current.input.trim();
    if (text === '') {
      this.set({ error: { key: 'assistant.errorTextEmpty' } });
      return;
    }
    if (charCount(text) > this.messageMaxChars) {
      this.set({
        error: { key: 'assistant.errorTextTooLong', vars: { max: this.messageMaxChars } },
      });
      return;
    }
    const draft = this.options.form.draft();
    const refused = this.options.checkDraft(draft);
    if (refused !== null) {
      this.set({ error: refused });
      return;
    }

    const abort = new AbortController();
    this.inFlight = abort;
    this.answerBreak = false;
    this.set({ sending: true, answer: '', error: null });
    const answer: Answer = { done: null, failed: null };
    try {
      if (this.sessionId === null) {
        const session = await this.options.transport.open(draft);
        if (abort.signal.aborted) {
          return;
        }
        this.adopt(session);
      }
      const id = this.sessionId;
      if (id === null) {
        return;
      }
      await this.options.transport.send(id, { text, draft }, abort.signal, (event) => {
        this.receive(event, answer);
      });
      if (abort.signal.aborted) {
        return;
      }
      if (answer.done !== null) {
        await this.settle(answer.done, text, abort.signal);
      } else if (answer.failed !== null) {
        this.fail(answer.failed);
      } else {
        this.set({ error: { key: 'assistant.errorInterrupted', retryable: true } });
      }
    } catch (error) {
      if (!abort.signal.aborted) {
        await this.failRequest(error);
      }
    } finally {
      if (this.inFlight === abort) {
        this.inFlight = null;
      }
      this.set({ sending: false, answer: null });
    }
  }

  /**
   * Forgets the conversation: its turns, the session id kept in the browser and the box. The form keeps what it holds. An
   * answer in progress is stopped.
   */
  startOver(): void {
    this.inFlight?.abort();
    this.inFlight = null;
    this.endSession();
    this.set({ input: '', answer: null, sending: false, error: null });
  }

  /** The session of the ticket that is being made, when the assistant took part in it; `null` otherwise. */
  ticketSessionId(): string | null {
    return this.touched ? this.sessionId : null;
  }

  /** Called once the ticket is made: the conversation is over. */
  reset(): void {
    this.startOver();
  }

  /** Stops whatever runs and forgets the listeners. The page calls it when the chat goes away. */
  dispose(): void {
    this.inFlight?.abort();
    this.inFlight = null;
    if (this.highlightTimer !== null) {
      clearTimeout(this.highlightTimer);
      this.highlightTimer = null;
    }
    this.listeners.clear();
  }

  private set(patch: Partial<ChatState>): void {
    this.state = { ...this.state, ...patch };
    for (const listener of this.listeners) {
      listener();
    }
  }

  /** Takes a session as the conversation's: its id is kept, and its turns and limit are shown. */
  private adopt(session: AssistantSessionDto): void {
    this.sessionId = session.id;
    this.options.store.write(session.id);
    if (session.transcript.some((item) => item.role === 'assistant')) {
      this.touched = true;
    }
    this.set({
      turns: turnsOf(session.transcript),
      turnsLeft: Math.max(0, session.max_turns - session.user_messages),
      notice: { provider: session.provider, trainsOnContent: session.trains_on_content },
    });
  }

  private receive(event: ChatEvent, answer: Answer): void {
    const data = parseData(event.data);
    if (!isRecord(data)) {
      return;
    }
    switch (event.event) {
      case 'text':
        if (typeof data.text === 'string' && data.text !== '') {
          const before = this.state.answer ?? '';
          // The stored answer joins the texts of its model turns by a blank line, so the streamed one does too (item 13).
          const turnStart = this.answerBreak && before !== '' ? '\n\n' : '';
          this.answerBreak = false;
          this.set({ answer: before + turnStart + data.text });
        }
        return;
      case 'draft':
        // A draft follows a model turn that called the tool: the text after it is the text of the next turn.
        this.answerBreak = true;
        this.applyDraft(data);
        return;
      case 'done': {
        const message = data.message;
        if (
          isRecord(message) &&
          typeof message.id === 'string' &&
          typeof message.text === 'string' &&
          typeof data.turns_left === 'number'
        ) {
          answer.done = { id: message.id, text: message.text, turnsLeft: data.turns_left };
        }
        return;
      }
      case 'error':
        if (typeof data.code === 'string') {
          answer.failed = { code: data.code, retryable: data.retryable === true };
        }
        return;
      default:
        return;
    }
  }

  /** Writes what the assistant changed into the form, and marks it for a moment. */
  private applyDraft(data: Record<string, unknown>): void {
    const draft = data.draft;
    const changed = data.changed;
    if (!isRecord(draft) || !Array.isArray(changed)) {
      return;
    }
    const names = changed.filter((name): name is string => typeof name === 'string');
    const written = this.options.form.apply(draft as AssistantDraft, names);
    if (written.length === 0) {
      return;
    }
    this.touched = true;
    this.set({ changed: written });
    if (this.highlightTimer !== null) {
      clearTimeout(this.highlightTimer);
    }
    this.highlightTimer = setTimeout(() => {
      this.highlightTimer = null;
      this.set({ changed: [] });
    }, this.highlightMs);
  }

  /** The exchange completed: the stored turns come from the server, and the box is emptied when it still holds the sent text. */
  private async settle(
    done: NonNullable<Answer['done']>,
    text: string,
    signal: AbortSignal,
  ): Promise<void> {
    const id = this.sessionId;
    let turns: ChatTurn[] | null = null;
    if (id !== null) {
      try {
        const session = await this.options.transport.session(id);
        turns = turnsOf(session.transcript);
      } catch {
        turns = null;
      }
    }
    if (signal.aborted) {
      return;
    }
    // Without the stored turns, the turns are the ones this page knows: the sent text and the final answer.
    const local: ChatTurn[] = [
      ...this.state.turns,
      { id: this.nextLocalId(), role: 'user', text },
      { id: done.id, role: 'assistant', text: done.text },
    ];
    this.touched = true;
    this.set({
      turns: turns ?? local,
      input: this.state.input.trim() === text ? '' : this.state.input,
      turnsLeft: done.turnsLeft,
      error: null,
      // The streamed answer leaves in the same change that stores it: the answer is one bubble at every state (item 13).
      answer: null,
    });
  }

  private fail(failed: NonNullable<Answer['failed']>): void {
    if (failed.code === 'closed') {
      this.endSession();
      this.set({ error: { key: 'assistant.errorSessionClosed' } });
      return;
    }
    if (failed.code === 'not_available') {
      this.set({ unavailable: true, error: { key: 'assistant.errorNotAvailable' } });
      this.options.onUnavailable();
      return;
    }
    this.set({
      error: {
        key: EXCHANGE_MESSAGES[failed.code] ?? 'assistant.errorInternal',
        retryable: failed.retryable,
      },
    });
  }

  /** A request the server refused, or one that never answered, becomes the sentence of its status. */
  private async failRequest(error: unknown): Promise<void> {
    if (!isChatFailure(error)) {
      this.set({ error: { key: 'assistant.errorInterrupted', retryable: true } });
      return;
    }
    switch (error.status) {
      case 0:
        this.set({ error: { key: 'errors.unreachable', retryable: true } });
        return;
      case 401:
        this.set({ error: { key: 'errors.unauthorized' } });
        return;
      case 403:
        this.set({ unavailable: true, error: { key: 'assistant.errorForbidden' } });
        this.options.onUnavailable();
        return;
      case 404:
        this.endSession();
        this.set({ error: { key: 'assistant.errorSessionGone', retryable: true } });
        return;
      case 409:
        await this.conflict();
        return;
      case 422:
        this.set({
          error:
            'text' in error.fields
              ? {
                  key: 'assistant.errorTextTooLong',
                  vars: { max: this.messageMaxChars },
                }
              : { key: 'assistant.errorDraftInvalid', retryable: true },
        });
        return;
      case 429: {
        const minutes = Math.max(1, Math.ceil((error.retryAfter ?? 60) / 60));
        this.set({
          error: {
            key: 'assistant.errorRateLimited',
            vars: { count: minutes },
            count: minutes,
            retryable: true,
          },
        });
        return;
      }
      default:
        this.set({
          error: { key: error.status >= 500 ? 'assistant.errorInternal' : 'errors.generic' },
        });
    }
  }

  /**
   * A conflict has several causes (the conversation made a ticket, was closed, has no messages left, or the assistant cannot
   * answer now), so the conversation says which one holds before it shows a sentence.
   */
  private async conflict(): Promise<void> {
    const id = this.sessionId;
    let session: AssistantSessionDto | null = null;
    if (id !== null) {
      try {
        session = await this.options.transport.session(id);
      } catch {
        session = null;
      }
    }
    if (session === null) {
      this.conflictUnknown();
      return;
    }
    if (session.status === 'submitted' || session.ticket_key !== null) {
      this.endSession();
      this.set({ error: { key: 'assistant.errorSessionSubmitted' } });
      return;
    }
    if (session.status === 'closed') {
      this.endSession();
      this.set({ error: { key: 'assistant.errorSessionClosed' } });
      return;
    }
    if (session.user_messages >= session.max_turns) {
      // The notice of the chat says the limit is reached; the box is closed until a new conversation starts.
      this.set({ turnsLeft: 0, error: null });
      return;
    }
    this.conflictUnknown();
  }

  private conflictUnknown(): void {
    this.set({ error: { key: 'assistant.errorConflict', retryable: true } });
    this.options.onUnavailable();
  }

  /** Forgets the session id, its turns and its limit. The next message opens a new conversation. */
  private endSession(): void {
    this.sessionId = null;
    this.touched = false;
    this.options.store.write(null);
    this.set({ turns: [], turnsLeft: null, changed: [], notice: null });
  }

  private nextLocalId(): string {
    this.localTurns += 1;
    return `local-${this.localTurns}`;
  }
}
