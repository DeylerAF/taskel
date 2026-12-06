'use client';

import { useQueryClient } from '@tanstack/react-query';
import { Loader2Icon } from 'lucide-react';
import type { KeyboardEvent } from 'react';
import { MarkdownText } from '@/components/common/markdown-text';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import { ASSISTANT_STATUS_KEY } from '@/hooks/use-assistant';
import type { AssistantChat, ChatMessage, ChatState } from '@/lib/assistant/chat';
import {
  FORM_FIELD_LABEL_KEYS,
  FORM_INPUT_IDS,
  isFormField,
  missingFields,
  type FormField,
  type MissingFields,
  type TicketFormValues,
} from '@/lib/assistant/form';
import { countKey, useI18n, type Translate } from '@/lib/i18n/i18n-provider';
import type { Locale } from '@/lib/i18n/locales';
import { cn } from '@/lib/utils';
import type { ModelProvider } from '@/types/api';

/** The id of the message box, so that its label and its hint can name it. */
const MESSAGE_ID = 'assistant-message';

export interface AssistantPanelProps {
  /** The id of the panel, which the toggle of a narrow screen names. */
  id: string;
  className?: string;
  chat: AssistantChat;
  state: ChatState;
  /** The values of the ticket form, which the list of what is missing follows. */
  values: TicketFormValues;
  /** The provider the notice names, or `null` when no conversation and no available status says which one. */
  provider: ModelProvider | null;
  trainsOnContent: boolean;
}

/**
 * The chat beside the new-ticket form (docs/milestones/M6-assistant.md, App). It shows a notice that stays visible (the AI, the
 * company that runs it, that the chat is sent to it, that the form can be filled by hand, and the training mark), the list of
 * what the form still lacks, the conversation as it streams, the sentence of any failure, and the box for the next message.
 */
export function AssistantPanel({
  id,
  className,
  chat,
  state,
  values,
  provider,
  trainsOnContent,
}: AssistantPanelProps) {
  const { t, locale } = useI18n();
  const queryClient = useQueryClient();
  const company =
    provider === null
      ? ''
      : t(provider === 'anthropic' ? 'assistant.company.anthropic' : 'assistant.company.meta');
  const locked =
    state.sending || !state.ready || state.unavailable || state.shareSpent || state.turnsLeft === 0;
  const changed = state.changed.filter(isFormField);
  const hasConversation = state.turns.length > 0 || state.answer !== null;

  function sendFromKeyboard(event: KeyboardEvent<HTMLTextAreaElement>) {
    if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
      event.preventDefault();
      void chat.send();
    }
  }

  return (
    <section
      id={id}
      aria-labelledby={`${id}-title`}
      className={cn(
        'flex min-w-0 flex-col gap-4 rounded-lg border border-border bg-card p-4',
        className,
      )}
    >
      <div className="flex flex-col gap-2">
        <div className="flex items-center justify-between gap-3">
          <h2 id={`${id}-title`} className="text-sm font-semibold">
            {t('assistant.title')}
          </h2>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="shrink-0"
            disabled={state.sending}
            onClick={() => {
              chat.startOver();
              // The next conversation takes the settings of now: the notice names the provider the status reports.
              void queryClient.invalidateQueries({ queryKey: ASSISTANT_STATUS_KEY });
            }}
          >
            {t('assistant.startOver')}
          </Button>
        </div>
        <p className="text-sm text-muted-foreground">{t('assistant.intro')}</p>
      </div>
      {hasConversation ? (
        <p className="text-xs text-muted-foreground">{t('assistant.startOverHint')}</p>
      ) : null}

      {provider !== null ? (
        <div className="flex flex-col gap-2 rounded-md bg-muted/60 p-3 text-xs leading-relaxed text-muted-foreground">
          <p>
            {t('assistant.notice', { company })} {t('assistant.noticeForm')}
          </p>
          {trainsOnContent ? (
            // A training tier says what the person writes may train the provider's models: its own line, in the text colour.
            <p className="font-medium text-foreground">
              {t('assistant.noticeTraining', { company })}
            </p>
          ) : null}
        </div>
      ) : null}

      <MissingList missing={missingFields(values)} />

      <div
        role="log"
        aria-busy={state.sending}
        className="flex max-h-[28rem] min-w-0 flex-col gap-3 overflow-y-auto pr-1"
      >
        {state.turns.map((turn) => (
          <Bubble key={turn.id} role={turn.role} text={turn.text} />
        ))}
        {state.answer === '' ? (
          <p role="status" className="flex items-center gap-2 text-sm text-muted-foreground">
            <Loader2Icon aria-hidden="true" className="size-4 animate-spin" />
            {t('assistant.waiting')}
          </p>
        ) : null}
        {state.answer ? <Bubble role="assistant" text={state.answer} /> : null}
      </div>

      {changed.length > 0 ? (
        <p role="status" className="text-xs text-muted-foreground">
          {t('assistant.changedNotice', {
            fields: changed.map((field) => t(FORM_FIELD_LABEL_KEYS[field])).join(', '),
          })}
        </p>
      ) : null}
      {state.turnsLeft !== null && state.turnsLeft > 0 ? (
        <p className="text-xs text-muted-foreground">
          {t(countKey('assistant.turnsLeft', state.turnsLeft, locale), { count: state.turnsLeft })}
        </p>
      ) : null}
      {state.turnsLeft === 0 ? (
        <p role="status" className="text-sm">
          {t('assistant.errorTurnsUsed')}
        </p>
      ) : null}
      {state.shareSpent ? (
        // The person's daily share is spent: the sentence of the share replaces the refusal of the server (milestone M5-0A, item 14).
        <p role="status" className="text-sm">
          {t('assistant.shareSpent')}
        </p>
      ) : null}
      {state.error !== null && !state.shareSpent ? (
        <p role="alert" className="text-sm text-destructive">
          {messageOf(state.error, locale, t)}
        </p>
      ) : null}

      <form
        className="flex flex-col gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void chat.send();
        }}
      >
        <Label htmlFor={MESSAGE_ID}>{t('assistant.inputLabel')}</Label>
        <Textarea
          id={MESSAGE_ID}
          className="min-h-20"
          value={state.input}
          disabled={locked}
          aria-describedby="assistant-message-hint"
          onChange={(event) => chat.setInput(event.target.value)}
          onKeyDown={sendFromKeyboard}
        />
        <p id="assistant-message-hint" className="text-xs text-muted-foreground">
          {t('assistant.inputHint')}
        </p>
        <div className="flex justify-end">
          <Button type="submit" disabled={locked || state.input.trim() === ''}>
            {state.sending ? t('assistant.sending') : t('assistant.send')}
          </Button>
        </div>
      </form>
    </section>
  );
}

/** The text of one turn. The assistant's text is Markdown, shown like the text of a ticket: no raw HTML, nothing loaded. */
function Bubble({ role, text }: { role: 'user' | 'assistant'; text: string }) {
  const { t } = useI18n();
  const mine = role === 'user';
  return (
    <div className={cn('flex min-w-0 flex-col gap-1', mine ? 'items-end' : 'items-start')}>
      <span className="text-xs text-muted-foreground">
        {mine ? t('assistant.you') : t('assistant.speaker')}
      </span>
      <div
        data-bubble={role}
        className={cn(
          'max-w-[90%] min-w-0 rounded-lg px-3 py-2 text-sm',
          mine ? 'whitespace-pre-wrap break-words bg-primary/10' : 'border border-border',
        )}
      >
        {mine ? text : <MarkdownText text={text} links="text" />}
      </div>
    </div>
  );
}

/** The list of what the form still lacks. Each name moves the focus to its field. */
function MissingList({ missing }: { missing: MissingFields }) {
  const { t } = useI18n();
  if (missing.required.length === 0 && missing.recommended.length === 0) {
    return <p className="text-sm text-muted-foreground">{t('assistant.missingNone')}</p>;
  }
  return (
    <div className="flex flex-col gap-2 text-sm">
      <h3 className="font-medium">{t('assistant.missingTitle')}</h3>
      {missing.required.length > 0 ? (
        <MissingGroup label={t('assistant.missingRequired')} fields={missing.required} />
      ) : null}
      {missing.recommended.length > 0 ? (
        <MissingGroup label={t('assistant.missingRecommended')} fields={missing.recommended} />
      ) : null}
    </div>
  );
}

function MissingGroup({ label, fields }: { label: string; fields: FormField[] }) {
  const { t } = useI18n();
  return (
    <div className="flex flex-col gap-1.5">
      <p className="text-xs text-muted-foreground">{label}</p>
      <ul className="flex flex-wrap gap-1.5">
        {fields.map((field) => (
          <li key={field}>
            <button
              type="button"
              className="rounded-full border border-border px-2.5 py-0.5 text-xs transition-colors hover:bg-muted"
              onClick={() => document.getElementById(FORM_INPUT_IDS[field])?.focus()}
            >
              {t(FORM_FIELD_LABEL_KEYS[field])}
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The sentence of a failure or a limit, in the locale, with its count in the form of its plural. */
function messageOf(message: ChatMessage, locale: Locale, t: Translate): string {
  const key =
    message.count !== undefined ? countKey(message.key, message.count, locale) : message.key;
  return t(key, message.vars);
}
