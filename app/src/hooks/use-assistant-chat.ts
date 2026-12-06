'use client';

import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useMemo, useSyncExternalStore } from 'react';
import {
  getAssistantSession,
  openAssistantSession,
  sendAssistantMessage,
} from '@/lib/api/assistant';
import {
  AssistantChat,
  initialChatState,
  type ChatForm,
  type ChatMessage,
  type ChatState,
  type ChatStore,
  type ChatTransport,
} from '@/lib/assistant/chat';
import {
  DRAFT_FIELD_OF,
  FORM_FIELDS,
  FORM_INPUT_IDS,
  TICKET_FORM_DEFAULTS,
  draftTooLong,
  formFieldOf,
  formToDraft,
  formValueOf,
  type FormField,
  type TicketFormValues,
} from '@/lib/assistant/form';
import { readEventStream } from '@/lib/assistant/sse';
import { readStorage, writeStorage } from '@/lib/storage';
import { TICKET_LIMITS } from '@/lib/tickets';
import type { AssistantDraft } from '@/types/api';
import { ASSISTANT_STATUS_KEY } from '@/hooks/use-assistant';

// The conversation of the new-ticket page (docs/milestones/M6-assistant.md, App). The conversation itself is `AssistantChat`
// (lib/assistant/chat.ts); this file connects it to the API, to the browser's memory and to the form.

/** The form as the conversation writes into it: its values, and the setter of each of its fields. */
export interface TicketFormHandle {
  getValues(): TicketFormValues;
  setValue(name: FormField, value: string): void;
}

/** The browser's memory of the conversation: the session id, so that a reload finds it again. A per-viewer convenience only. */
export const ASSISTANT_SESSION_KEY = 'qd.assistantSession';

/** True while the person types in a field, or has its menu open: the assistant leaves that field alone. */
function isBeingEdited(inputId: string): boolean {
  const element = document.getElementById(inputId);
  if (element === null) {
    return false;
  }
  return document.activeElement === element || element.getAttribute('aria-expanded') === 'true';
}

/** Writes the fields that a draft event changed into the form, except a field being edited. Returns the fields written. */
function applyChanges(form: TicketFormHandle, draft: AssistantDraft, changed: string[]): string[] {
  const written: string[] = [];
  for (const name of changed) {
    const field = formFieldOf(name);
    if (field === null || isBeingEdited(FORM_INPUT_IDS[field])) {
      continue;
    }
    form.setValue(field, formValueOf(field, draft[DRAFT_FIELD_OF[field]]));
    written.push(field);
  }
  return written;
}

/** Fills the form from the draft of a restored conversation. A field the person has written in keeps what they wrote. */
function restoreDraft(form: TicketFormHandle, draft: AssistantDraft): void {
  const values = form.getValues();
  for (const field of FORM_FIELDS) {
    const value = draft[DRAFT_FIELD_OF[field]];
    if (value === null || values[field] !== TICKET_FORM_DEFAULTS[field]) {
      continue;
    }
    form.setValue(field, formValueOf(field, value));
  }
}

/** The new-ticket form as the conversation reads and writes it. The form still checks and sends the ticket. */
export function ticketFormBridge(form: TicketFormHandle): ChatForm {
  return {
    draft: () => formToDraft(form.getValues()),
    apply: (draft, changed) => applyChanges(form, draft, changed),
    restore: (draft) => restoreDraft(form, draft),
  };
}

/** The calls of the conversation, over the API. A refused call rejects with the `ApiError` of the client. */
const CHAT_TRANSPORT: ChatTransport = {
  open: (draft) => openAssistantSession(draft),
  session: (id) => getAssistantSession(id),
  send: async (id, body, signal, onEvent) => {
    const response = await sendAssistantMessage(id, body, signal);
    if (response.body === null) {
      throw new TypeError('the answer has no body');
    }
    await readEventStream(response.body, onEvent);
  },
};

const CHAT_STORE: ChatStore = {
  read: () => {
    const stored = readStorage(ASSISTANT_SESSION_KEY);
    return stored === null || stored === '' ? null : stored;
  },
  write: (sessionId) => writeStorage(ASSISTANT_SESSION_KEY, sessionId),
};

/** The draft's texts must fit a ticket: a message the ticket would refuse is not sent. */
function checkDraftLimits(draft: AssistantDraft): ChatMessage | null {
  return draftTooLong(draft, TICKET_LIMITS) ? { key: 'assistant.errorDraftTooLong' } : null;
}

const IDLE_CHAT: ChatState = initialChatState();

function noSubscription(): void {
  return undefined;
}

export interface AssistantChatHandle {
  /** The conversation, or `null` while the chat is not shown (and until it has started). */
  chat: AssistantChat | null;
  /** What the chat shows now. */
  state: ChatState;
}

/**
 * The conversation of the new-ticket page. It exists while `enabled` is true, which the page sets when the status says the
 * assistant is available to the caller. It restores the conversation the browser kept, and it stops when the page goes away.
 */
export function useAssistantChat({
  enabled,
  form,
  messageMaxChars,
  available,
  shareSpent,
}: {
  enabled: boolean;
  form: ChatForm;
  messageMaxChars?: number;
  /** Whether the status says the assistant is available to the caller. */
  available: boolean;
  /** Whether the status says the caller's daily share of the assistant is spent. */
  shareSpent: boolean;
}): AssistantChatHandle {
  const queryClient = useQueryClient();
  // Building the conversation has no effect outside it: the network and the browser's memory are used only by `start`, below.
  const chat = useMemo(
    () =>
      enabled
        ? new AssistantChat({
            transport: CHAT_TRANSPORT,
            form,
            store: CHAT_STORE,
            checkDraft: checkDraftLimits,
            onUnavailable: () => {
              void queryClient.invalidateQueries({ queryKey: ASSISTANT_STATUS_KEY });
            },
          })
        : null,
    [enabled, form, queryClient],
  );

  // A conversation restores itself once and stops when its chat goes away (the page leaves, or the assistant becomes unavailable).
  useEffect(() => {
    if (chat === null) {
      return undefined;
    }
    void chat.start();
    return () => {
      chat.dispose();
    };
  }, [chat]);

  useEffect(() => {
    if (chat !== null && messageMaxChars !== undefined) {
      chat.configure({ messageMaxChars });
    }
  }, [chat, messageMaxChars]);

  // The box follows the status: a spent share shuts it, and a status that says available opens it again (milestone M5-0A, item 14).
  useEffect(() => {
    chat?.setStatus({ available, shareSpent });
  }, [chat, available, shareSpent]);

  const subscribe = useCallback(
    (listener: () => void) => (chat === null ? noSubscription : chat.subscribe(listener)),
    [chat],
  );
  const snapshot = useCallback(() => (chat === null ? IDLE_CHAT : chat.getState()), [chat]);
  const state = useSyncExternalStore(subscribe, snapshot, () => IDLE_CHAT);
  return { chat, state };
}
