'use client';

import { useRef, useState, type KeyboardEvent } from 'react';
import { toast } from 'sonner';
import { ConfirmAction } from '@/components/common/confirm-action';
import { MarkdownText } from '@/components/common/markdown-text';
import { AttachmentList } from '@/components/portal/attachment-list';
import { SolutionLine } from '@/components/tickets/solution-line';
import { type MessageKind, MessageKindBadge } from '@/components/tickets/ticket-badges';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Textarea } from '@/components/ui/textarea';
import { useEarlierItems } from '@/hooks/use-earlier-items';
import { useDiscardDraft, useEditDraft, useSendDraft } from '@/hooks/use-tickets';
import { errorMessageKey } from '@/lib/api/errors';
import { listEarlierMessages } from '@/lib/api/tickets';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { TICKET_LIMITS } from '@/lib/tickets';
import { cn } from '@/lib/utils';
import { charCount } from '@/lib/validation';
import type { AttachmentDto, TicketMessageDto } from '@/types/api';

/**
 * The thread of a ticket as staff read it: the sent messages oldest first, each labelled with its kind (a client's message,
 * a public reply, an internal note), then the drafts. An internal note has a dashed, muted look and a lock; a draft has the
 * accent border and its own actions. The detail carries the newest messages; "Show earlier messages" loads the older ones
 * while the notice says how many the ticket has in all.
 */
export function TicketThread({
  ticketKey,
  messages,
  drafts,
  attachments,
  total,
}: {
  ticketKey: string;
  messages: TicketMessageDto[];
  drafts: TicketMessageDto[];
  attachments: AttachmentDto[];
  total: number;
}) {
  const t = useT();
  const list = useRef<HTMLOListElement>(null);
  const earlier = useEarlierItems({
    newest: messages,
    total,
    loadPage: (before) => listEarlierMessages(ticketKey, before),
    list,
  });

  return (
    <section aria-labelledby="ticket-thread-title" className="flex flex-col gap-3">
      <h2 id="ticket-thread-title" className="text-sm font-semibold">
        {t('tickets.thread')}
      </h2>
      {earlier.hasEarlier ? (
        <>
          <p className="text-sm text-muted-foreground">
            {t('portal.messagesTruncated', { shown: earlier.items.length, total })}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="self-start"
            disabled={earlier.loading}
            onClick={() => {
              earlier.showEarlier().catch((error: unknown) => {
                toast.error(t(errorMessageKey(error)));
              });
            }}
          >
            {earlier.loading ? t('common.loading') : t('tickets.showEarlierMessages')}
          </Button>
        </>
      ) : null}
      {earlier.items.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('tickets.noMessages')}</p>
      ) : (
        <ol ref={list} className="flex flex-col gap-3">
          {earlier.items.map((message) => (
            <ThreadMessage
              key={message.id}
              message={message}
              files={attachments.filter((file) => file.message_id === message.id)}
            />
          ))}
        </ol>
      )}
      {drafts.length > 0 ? (
        <section aria-labelledby="ticket-drafts-title" className="mt-6 flex flex-col gap-3">
          <h3 id="ticket-drafts-title" className="text-sm font-semibold">
            {t('tickets.drafts', { count: drafts.length })}
          </h3>
          <p className="text-xs text-muted-foreground">{t('tickets.draftsHint')}</p>
          <ol className="flex flex-col gap-3">
            {drafts.map((draft) => (
              <DraftMessage
                key={draft.id}
                ticketKey={ticketKey}
                draft={draft}
                files={attachments.filter((file) => file.message_id === draft.id)}
              />
            ))}
          </ol>
        </section>
      ) : null}
    </section>
  );
}

/** A sent message: a client's, a public reply or an internal note, each with its label. */
function ThreadMessage({ message, files }: { message: TicketMessageDto; files: AttachmentDto[] }) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const internal = message.visibility === 'internal';
  const kind: MessageKind = internal ? 'internal' : message.author_is_staff ? 'reply' : 'client';

  return (
    <li
      data-message-kind={kind}
      className={cn(
        'flex flex-col gap-3 rounded-lg p-4',
        internal ? 'border border-dashed border-border bg-muted/50' : 'border border-border',
      )}
    >
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
        <MessageKindBadge kind={kind} />
        <span className="text-sm font-medium text-foreground">
          {message.author_name ?? t('common.unknown')}
        </span>
        {message.author_is_agent ? <Badge variant="outline">{t('agents.badge')}</Badge> : null}
        <span>{formatDateTime(message.sent_at, locale, viewer.timezone)}</span>
      </div>
      <MarkdownText text={message.body} />
      {message.solution ? <SolutionLine solution={message.solution} /> : null}
      <AttachmentList attachments={files} />
    </li>
  );
}

/**
 * A public draft: staff only until someone sends it. It can be edited, sent (after a question, because the client reads it
 * at once) or discarded with its files.
 */
function DraftMessage({
  ticketKey,
  draft,
  files,
}: {
  ticketKey: string;
  draft: TicketMessageDto;
  files: AttachmentDto[];
}) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const can = useCan();
  const edit = useEditDraft();
  const send = useSendDraft();
  const discard = useDiscardDraft();
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState('');
  const [tooLong, setTooLong] = useState(false);
  const busy = edit.isPending || send.isPending || discard.isPending;

  function save() {
    const body = text.trim();
    if (body === '' || busy) {
      return;
    }
    if (charCount(body) > TICKET_LIMITS.message) {
      setTooLong(true);
      return;
    }
    setTooLong(false);
    edit.mutate(
      { key: ticketKey, id: draft.id, body: { body } },
      {
        onSuccess: () => {
          setEditing(false);
          toast.success(t('tickets.draftSaved'));
        },
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  }

  return (
    <li
      data-message-kind="draft"
      className="flex flex-col gap-3 rounded-lg border-2 border-primary bg-accent/40 p-4"
    >
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
        <MessageKindBadge kind="draft" />
        {draft.drafted_via === 'mcp' ? (
          <Badge variant="secondary">{t('tickets.draftedWithClaude')}</Badge>
        ) : null}
        <span className="text-sm font-medium text-foreground">
          {draft.author_name ?? t('common.unknown')}
        </span>
        <span>{formatDateTime(draft.created_at, locale, viewer.timezone)}</span>
      </div>
      <p className="text-xs text-muted-foreground">{t('tickets.draftNotice')}</p>

      {editing ? (
        <form
          noValidate
          className="flex flex-col gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            save();
          }}
        >
          <Textarea
            aria-label={t('tickets.draftEditLabel')}
            aria-describedby={`draft-edit-hint-${draft.id}`}
            aria-invalid={tooLong ? true : undefined}
            className="min-h-32"
            value={text}
            disabled={busy}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event: KeyboardEvent<HTMLTextAreaElement>) => {
              if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
                event.preventDefault();
                save();
              }
            }}
          />
          <p
            id={`draft-edit-hint-${draft.id}`}
            className={cn('text-xs', tooLong ? 'text-destructive' : 'text-muted-foreground')}
          >
            {tooLong
              ? t('portal.textTooLong', { max: TICKET_LIMITS.message })
              : t('tickets.composerHint')}
          </p>
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" size="sm" onClick={() => setEditing(false)}>
              {t('common.cancel')}
            </Button>
            <Button type="submit" size="sm" disabled={busy || text.trim() === ''}>
              {edit.isPending ? t('common.saving') : t('common.save')}
            </Button>
          </div>
        </form>
      ) : (
        <MarkdownText text={draft.body} />
      )}
      {draft.solution ? <SolutionLine solution={draft.solution} /> : null}

      <AttachmentList attachments={files} />

      {editing || !can('tickets_work') ? null : (
        <div className="flex flex-wrap justify-end gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => {
              setText(draft.body);
              setTooLong(false);
              setEditing(true);
            }}
          >
            {t('common.edit')}
          </Button>
          {can('tickets_reply') ? (
            <ConfirmAction
              trigger={
                <Button type="button" size="sm" disabled={busy}>
                  {t('tickets.sendDraft')}
                </Button>
              }
              title={t('tickets.sendTitle')}
              description={t('tickets.sendDescription')}
              confirmLabel={t('tickets.sendConfirm')}
              confirmVariant="default"
              onConfirm={() =>
                send.mutate(
                  { key: ticketKey, id: draft.id },
                  {
                    onSuccess: () => toast.success(t('tickets.draftSent')),
                    onError: (error) => toast.error(t(errorMessageKey(error))),
                  },
                )
              }
            />
          ) : null}
          <ConfirmAction
            trigger={
              <Button type="button" variant="outline" size="sm" disabled={busy}>
                {t('tickets.discardDraft')}
              </Button>
            }
            title={t('tickets.discardTitle')}
            description={t('tickets.discardDescription')}
            confirmLabel={t('tickets.discardConfirm')}
            onConfirm={() =>
              discard.mutate(
                { key: ticketKey, id: draft.id },
                {
                  onSuccess: () => toast.success(t('tickets.draftDiscarded')),
                  onError: (error) => toast.error(t(errorMessageKey(error))),
                },
              )
            }
          />
        </div>
      )}
    </li>
  );
}
