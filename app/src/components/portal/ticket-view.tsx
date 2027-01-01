'use client';

import Link from 'next/link';
import { ArrowLeft } from 'lucide-react';
import { useEffect, useRef, type ReactNode } from 'react';
import { toast } from 'sonner';
import { ConfirmAction } from '@/components/common/confirm-action';
import { DetailItem } from '@/components/common/detail-item';
import { MarkdownText } from '@/components/common/markdown-text';
import { AttachmentList } from '@/components/portal/attachment-list';
import { AttachmentPicker } from '@/components/portal/attachment-picker';
import { ReplyBox } from '@/components/portal/reply-box';
import { SolutionPanel } from '@/components/portal/solution-panel';
import { TicketStatusBadge } from '@/components/portal/ticket-badges';
import { SolutionLine } from '@/components/tickets/solution-line';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Skeleton } from '@/components/ui/skeleton';
import { useDocumentTitle } from '@/hooks/use-document-title';
import { useEarlierItems } from '@/hooks/use-earlier-items';
import {
  useMarkTicketRead,
  useTicket,
  useUpdateTicket,
  useUploadTicketFiles,
} from '@/hooks/use-tickets';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { listEarlierClientMessages } from '@/lib/api/tickets';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { checkFiles, describeRejections } from '@/lib/attachments';
import { formatDateTime } from '@/lib/format';
import { type MessageKey, useI18n, useT } from '@/lib/i18n/i18n-provider';
import { TICKET_KIND_LABEL_KEYS, TICKET_PRIORITY_LABEL_KEYS } from '@/lib/labels';
import { isTicketClosed, ticketDocumentTitle } from '@/lib/tickets';
import type { ClientAttachmentDto, ClientMessageDto } from '@/types/api';

/**
 * A ticket as a client sees it (docs/milestones/M3-tickets.md, App): its header and fields, its text, the files on the ticket,
 * the public thread with the files of each message, a reply box and the close action. Opening it marks it read. Every part
 * comes from the client answer of the server; no staff field exists in it.
 */
export function TicketView({ ticketKey }: { ticketKey: string }) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const query = useTicket(ticketKey);
  const { mutate: markRead } = useMarkTicketRead();
  const { mutate: updateTicket, isPending: closing } = useUpdateTicket();
  const { mutate: uploadFiles, isPending: uploading } = useUploadTicketFiles();
  const ticket = query.data;
  const unread = ticket?.unread ?? false;
  useDocumentTitle(ticket ? ticketDocumentTitle(ticket) : null);

  // Opening the ticket marks it read. The mark also runs when a poll finds a newer message that is unread.
  useEffect(() => {
    if (unread) {
      markRead(ticketKey);
    }
  }, [unread, ticketKey, markRead]);

  // A failed poll keeps the ticket on screen; the error replaces the page only when there is no ticket to show.
  if (!ticket && query.isError) {
    const notFound = query.error instanceof ApiError && query.error.code === 'not_found';
    return (
      <TicketFrame>
        <p role="alert" className="text-sm text-destructive">
          {t(notFound ? 'portal.ticketNotFound' : errorMessageKey(query.error))}
        </p>
      </TicketFrame>
    );
  }
  if (!ticket) {
    return (
      <TicketFrame>
        <Skeleton className="h-8 w-2/3" />
        <Skeleton className="h-4 w-1/3" />
        <Skeleton className="h-40 w-full" />
      </TicketFrame>
    );
  }

  const closed = isTicketClosed(ticket.status);
  const ticketFiles = ticket.attachments.filter((attachment) => attachment.message_id === null);
  const behaviourFields: { label: MessageKey; text: string }[] = [
    { label: 'portal.stepsLabel', text: ticket.steps_to_reproduce },
    { label: 'portal.expectedLabel', text: ticket.expected_behavior },
    { label: 'portal.actualLabel', text: ticket.actual_behavior },
    { label: 'portal.environmentLabel', text: ticket.environment },
  ];
  const behaviour = behaviourFields.filter((item) => item.text.trim() !== '');

  return (
    <TicketFrame>
      <header className="flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex min-w-0 flex-col gap-2">
          <p className="font-mono text-sm text-muted-foreground">{ticket.key}</p>
          <h1 className="text-2xl font-semibold tracking-tight break-words">{ticket.title}</h1>
          <div className="flex flex-wrap items-center gap-2">
            <TicketStatusBadge status={ticket.status} />
            <span className="text-sm text-muted-foreground">
              {t(TICKET_KIND_LABEL_KEYS[ticket.kind])}
            </span>
          </div>
        </div>
        {ticket.status === 'closed' ? null : (
          <ConfirmAction
            trigger={
              <Button variant="outline" disabled={closing} className="shrink-0">
                {t('portal.closeTicket')}
              </Button>
            }
            title={t('portal.closeTitle')}
            description={t('portal.closeDescription')}
            confirmLabel={t('portal.closeConfirm')}
            confirmVariant="default"
            onConfirm={() =>
              updateTicket(
                { key: ticketKey, body: { status: 'closed' } },
                {
                  onSuccess: () => toast.success(t('portal.ticketClosed')),
                  onError: (error) => toast.error(t(errorMessageKey(error))),
                },
              )
            }
          />
        )}
      </header>

      {ticket.solution ? (
        <SolutionPanel
          key={ticket.solution.message_id}
          ticketKey={ticketKey}
          solution={ticket.solution}
          canAnswer={ticket.can_answer_solution}
        />
      ) : null}

      {ticket.status === 'waiting_client' && ticket.solution?.verdict !== null ? (
        <p className="rounded-lg border border-border bg-muted/40 p-3 text-sm">
          {t('portal.waitingNotice')}
        </p>
      ) : null}

      <dl className="grid gap-4 text-sm sm:grid-cols-2 lg:grid-cols-3">
        <DetailItem
          label={t('common.project')}
          value={ticket.project_name ?? t('portal.noProject')}
        />
        <DetailItem
          label={t('tasks.priorityLabel')}
          value={t(TICKET_PRIORITY_LABEL_KEYS[ticket.priority])}
        />
        <DetailItem
          label={t('portal.reporter')}
          value={ticket.reporter_name ?? t('common.unknown')}
        />
        <DetailItem
          label={t('common.created')}
          value={formatDateTime(ticket.created_at, locale, viewer.timezone)}
        />
        <DetailItem
          label={t('portal.updated')}
          value={formatDateTime(ticket.updated_at, locale, viewer.timezone)}
        />
      </dl>

      <section aria-labelledby="ticket-description-title" className="flex flex-col gap-2">
        <h2 id="ticket-description-title" className="text-sm font-semibold">
          {t('common.description')}
        </h2>
        <div className="rounded-lg border border-border p-4">
          <MarkdownText text={ticket.description} />
        </div>
      </section>

      {behaviour.length > 0 ? (
        <section aria-label={t('portal.bugHint')} className="flex flex-col gap-4">
          {behaviour.map((item) => (
            <div key={item.label} className="flex flex-col gap-2">
              <h2 className="text-sm font-semibold">{t(item.label)}</h2>
              <MarkdownText text={item.text} />
            </div>
          ))}
        </section>
      ) : null}

      <section aria-labelledby="ticket-files-title" className="flex flex-col gap-3">
        <h2 id="ticket-files-title" className="text-sm font-semibold">
          {t('portal.filesOnTicket')}
        </h2>
        {ticketFiles.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('portal.noFiles')}</p>
        ) : (
          <AttachmentList attachments={ticketFiles} />
        )}
        {closed ? null : (
          <AttachmentPicker
            id="ticket-files-add"
            disabled={uploading}
            onFiles={(incoming) => {
              const { accepted, rejected } = checkFiles(incoming, ticket.attachments.length);
              if (rejected.length > 0) {
                toast.error(t('portal.filesNotAdded', { list: describeRejections(rejected, t) }));
              }
              if (accepted.length > 0) {
                uploadFiles(
                  { key: ticketKey, files: accepted },
                  {
                    onSuccess: (refused) => {
                      if (refused.length > 0) {
                        toast.error(
                          t('portal.filesNotAdded', { list: describeRejections(refused, t) }),
                        );
                      } else {
                        toast.success(t('portal.fileAdded'));
                      }
                    },
                  },
                );
              }
            }}
          />
        )}
      </section>

      <ClientThread
        ticketKey={ticketKey}
        messages={ticket.messages}
        total={ticket.messages_total}
        attachments={ticket.attachments}
      />

      {closed ? (
        <p className="rounded-lg border border-border p-4 text-sm text-muted-foreground">
          {t('portal.closedNotice')}
        </p>
      ) : (
        <ReplyBox ticketKey={ticketKey} filesHeld={ticket.attachments.length} />
      )}
    </TicketFrame>
  );
}

/**
 * The public thread as a client reads it: the newest messages the detail carries, oldest first, and "Show earlier messages" for
 * the older ones. The notice says how many public messages the ticket has in all while some are left out.
 */
function ClientThread({
  ticketKey,
  messages,
  total,
  attachments,
}: {
  ticketKey: string;
  messages: ClientMessageDto[];
  total: number;
  attachments: ClientAttachmentDto[];
}) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const list = useRef<HTMLOListElement>(null);
  const earlier = useEarlierItems({
    newest: messages,
    total,
    loadPage: (before) => listEarlierClientMessages(ticketKey, before),
    list,
  });

  return (
    <section aria-labelledby="ticket-thread-title" className="flex flex-col gap-3">
      <h2 id="ticket-thread-title" className="text-sm font-semibold">
        {t('portal.thread')}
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
        <p className="text-sm text-muted-foreground">{t('portal.noReplies')}</p>
      ) : (
        <ol ref={list} className="flex flex-col gap-3">
          {earlier.items.map((message) => (
            <li
              key={message.id}
              className="flex flex-col gap-3 rounded-lg border border-border p-4"
            >
              <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1 text-xs text-muted-foreground">
                <span className="text-sm font-medium text-foreground">
                  {message.author_name ?? t('common.unknown')}
                </span>
                {message.author_is_staff ? (
                  <Badge variant="outline">{t('portal.staffBadge')}</Badge>
                ) : null}
                {message.author_is_agent ? (
                  <Badge variant="outline">{t('portal.agentBadge')}</Badge>
                ) : null}
                <span>{formatDateTime(message.sent_at, locale, viewer.timezone)}</span>
              </div>
              <MarkdownText text={message.body} />
              {message.solution ? <SolutionLine solution={message.solution} /> : null}
              <AttachmentList
                attachments={attachments.filter(
                  (attachment) => attachment.message_id === message.id,
                )}
              />
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

/** The frame of the page: a link back to the list, then the content. */
function TicketFrame({ children }: { children: ReactNode }) {
  const t = useT();

  return (
    <div className="mx-auto flex w-full max-w-4xl flex-col gap-6">
      <Link
        href="/portal/tickets/"
        className="inline-flex w-fit items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
      >
        <ArrowLeft aria-hidden="true" className="size-4" />
        {t('portal.backToTickets')}
      </Link>
      {children}
    </div>
  );
}
