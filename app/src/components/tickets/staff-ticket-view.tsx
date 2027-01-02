'use client';

import Link from 'next/link';
import { ArrowLeft, Pencil } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';
import { MarkdownText } from '@/components/common/markdown-text';
import { EditTicketDialog } from '@/components/tickets/edit-ticket-dialog';
import { ReleaseLine } from '@/components/tickets/release-line';
import { SolutionLine } from '@/components/tickets/solution-line';
import { StaffStatusBadge } from '@/components/tickets/ticket-badges';
import { TicketComposer } from '@/components/tickets/ticket-composer';
import { TicketSidePanel } from '@/components/tickets/ticket-side-panel';
import { TicketThread } from '@/components/tickets/ticket-thread';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Skeleton } from '@/components/ui/skeleton';
import { useDocumentTitle } from '@/hooks/use-document-title';
import { useMarkTicketRead, useStaffTicket } from '@/hooks/use-tickets';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import { type MessageKey, useI18n, useT } from '@/lib/i18n/i18n-provider';
import { TICKET_KIND_LABEL_KEYS, TICKET_PRIORITY_LABEL_KEYS } from '@/lib/labels';
import { ticketDocumentTitle } from '@/lib/tickets';

/** The frame of a ticket page for staff: a link back to the inbox, then the content. */
export function StaffTicketFrame({ children }: { children: ReactNode }) {
  const t = useT();

  return (
    <div className="mx-auto flex w-full max-w-6xl flex-col gap-6">
      <Link
        href="/tickets/"
        className="inline-flex w-fit items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
      >
        <ArrowLeft aria-hidden="true" className="size-4" />
        {t('tickets.backToInbox')}
      </Link>
      {children}
    </div>
  );
}

/**
 * One ticket as staff see it (docs/milestones/M3-tickets.md, App): its header, its text and the files of the ticket, the thread
 * with public replies, internal notes and drafts, the composer, and the side panel. Opening it marks it read. The page polls
 * like the lists, so a message from the client shows up without a reload.
 */
export function StaffTicketView({ ticketKey }: { ticketKey: string }) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const canWork = useCan()('tickets_work');
  const query = useStaffTicket(ticketKey);
  const { mutate: markRead } = useMarkTicketRead();
  const ticket = query.data;
  useDocumentTitle(ticket ? ticketDocumentTitle(ticket) : null);
  const unread = ticket?.unread ?? false;
  const [editing, setEditing] = useState(false);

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
      <StaffTicketFrame>
        <p role="alert" className="text-sm text-destructive">
          {t(notFound ? 'tickets.notFound' : errorMessageKey(query.error))}
        </p>
      </StaffTicketFrame>
    );
  }
  if (!ticket) {
    return (
      <StaffTicketFrame>
        <Skeleton className="h-8 w-2/3" />
        <Skeleton className="h-4 w-1/3" />
        <Skeleton className="h-64 w-full" />
      </StaffTicketFrame>
    );
  }

  const behaviourFields: { label: MessageKey; text: string }[] = [
    { label: 'portal.stepsLabel', text: ticket.steps_to_reproduce },
    { label: 'portal.expectedLabel', text: ticket.expected_behavior },
    { label: 'portal.actualLabel', text: ticket.actual_behavior },
    { label: 'portal.environmentLabel', text: ticket.environment },
  ];
  const behaviour = behaviourFields.filter((item) => item.text.trim() !== '');

  return (
    <StaffTicketFrame>
      <header className="flex flex-col gap-2">
        <div className="flex items-start justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-2">
            <p className="font-mono text-sm text-muted-foreground">{ticket.key}</p>
            <h1 className="text-2xl font-semibold tracking-tight break-words">{ticket.title}</h1>
          </div>
          {canWork ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="shrink-0"
              onClick={() => setEditing(true)}
            >
              <Pencil aria-hidden="true" />
              {t('tickets.editTitle')}
            </Button>
          ) : null}
        </div>
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <StaffStatusBadge status={ticket.status} />
          <Badge variant="outline">{t(TICKET_KIND_LABEL_KEYS[ticket.kind])}</Badge>
          <Badge variant="outline">{t(TICKET_PRIORITY_LABEL_KEYS[ticket.priority])}</Badge>
          {ticket.source === 'assistant' ? (
            <Badge variant="secondary">{t('tickets.writtenWithAssistant')}</Badge>
          ) : null}
          <span className="text-muted-foreground">{ticket.client_name}</span>
        </div>
      </header>
      <EditTicketDialog ticket={ticket} open={editing} onOpenChange={setEditing} />

      <div className="grid gap-8 lg:grid-cols-[minmax(0,1fr)_18rem]">
        <div className="flex min-w-0 flex-col gap-6">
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

          {ticket.solution ? (
            <section
              aria-labelledby="ticket-solution-title"
              className="flex flex-col gap-2 rounded-lg border-2 border-primary p-4"
            >
              <h2 id="ticket-solution-title" className="text-sm font-semibold">
                {t('solutions.staffTitle')}
              </h2>
              <SolutionLine solution={ticket.solution} />
              {ticket.solution.answered_at ? (
                <p className="text-sm text-muted-foreground">
                  {t('solutions.answeredBy', {
                    name: ticket.solution.answered_by_name ?? t('common.unknown'),
                    date: formatDateTime(ticket.solution.answered_at, locale, viewer.timezone),
                  })}
                </p>
              ) : null}
              {ticket.solution.verdict === 'accepted' ? (
                <ReleaseLine ticketKey={ticket.key} solution={ticket.solution} />
              ) : null}
            </section>
          ) : null}

          <TicketThread
            ticketKey={ticket.key}
            messages={ticket.messages}
            drafts={ticket.drafts}
            attachments={ticket.attachments}
            total={ticket.messages_total}
          />
          {canWork ? (
            <TicketComposer ticketKey={ticket.key} filesHeld={ticket.attachments.length} />
          ) : null}
        </div>

        <TicketSidePanel ticket={ticket} />
      </div>
    </StaffTicketFrame>
  );
}
