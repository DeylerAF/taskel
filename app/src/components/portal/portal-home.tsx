'use client';

import Link from 'next/link';
import { Plus } from 'lucide-react';
import { TicketTable } from '@/components/portal/ticket-table';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Skeleton } from '@/components/ui/skeleton';
import { usePortalSummary } from '@/hooks/use-portal';
import { useTicketList } from '@/hooks/use-tickets';
import { errorMessageKey } from '@/lib/api/errors';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { type MessageKey, useT } from '@/lib/i18n/i18n-provider';
import { ROLE_LABEL_KEYS } from '@/lib/labels';
import type { TicketStatusFilter } from '@/lib/tickets';
import type { PortalSummaryDto } from '@/types/api';

/** The three counters of the home, in reading order. Each one opens the list with its filter. */
const COUNTERS: { filter: TicketStatusFilter; label: MessageKey }[] = [
  { filter: 'open', label: 'portal.countOpen' },
  { filter: 'waiting', label: 'portal.countWaiting' },
  { filter: 'resolved', label: 'portal.countResolved' },
];

/**
 * `/portal/`: the home of a client user (docs/milestones/M3-tickets.md, App). Three counters say what is open, what waits
 * for the client and what is resolved, read from the portal summary (`GET /portal/summary`); the latest tickets follow, with
 * their unread marks.
 */
export function PortalHome() {
  const t = useT();
  const user = useCurrentUser();
  const recent = useTicketList({ sort: '-updated_at', limit: 5 });
  const summary = usePortalSummary();

  return (
    <div className="mx-auto flex w-full max-w-5xl flex-col gap-8">
      <div className="flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex min-w-0 flex-col gap-1">
          <h1 className="text-2xl font-semibold tracking-tight">
            {t('home.title', { name: user.name })}
          </h1>
          <p className="text-sm text-muted-foreground">
            {t('home.description', { role: t(ROLE_LABEL_KEYS[user.role]) })}
          </p>
        </div>
        <Button asChild className="shrink-0">
          <Link href="/portal/tickets/new/">
            <Plus />
            {t('portal.newTicket')}
          </Link>
        </Button>
      </div>

      <div className="grid gap-4 sm:grid-cols-3">
        {COUNTERS.map(({ filter, label }) => (
          <Counter key={filter} filter={filter} label={t(label)} summary={summary} />
        ))}
      </div>

      <section aria-labelledby="recent-tickets-title" className="flex flex-col gap-3">
        <div className="flex items-center justify-between gap-3">
          <h2 id="recent-tickets-title" className="text-lg font-semibold tracking-tight">
            {t('portal.recentTickets')}
          </h2>
          <Link
            href="/portal/tickets/"
            className="text-sm font-medium text-primary underline-offset-4 hover:underline"
          >
            {t('portal.viewAll')}
          </Link>
        </div>
        {recent.isPending ? <Skeleton className="h-40 w-full" /> : null}
        {recent.isError ? (
          <p role="alert" className="text-sm text-destructive">
            {t(errorMessageKey(recent.error))}
          </p>
        ) : null}
        {recent.isSuccess && recent.data.items.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('portal.noTickets')}</p>
        ) : null}
        {recent.isSuccess && recent.data.items.length > 0 ? (
          <TicketTable items={recent.data.items} />
        ) : null}
      </section>
    </div>
  );
}

/** One counter: the number of the client's tickets with the statuses of `filter`, and a link to that list. */
function Counter({
  filter,
  label,
  summary,
}: {
  filter: TicketStatusFilter;
  label: string;
  summary: { data: PortalSummaryDto | undefined; isError: boolean };
}) {
  const value = summary.data ? counterValue(filter, summary.data) : undefined;

  return (
    <Link
      href={`/portal/tickets/?status=${filter}`}
      className="rounded-xl outline-none focus-visible:ring-3 focus-visible:ring-ring/50"
    >
      <Card className="h-full transition-colors hover:bg-accent">
        <CardContent className="flex flex-col gap-1">
          <span className="text-sm text-muted-foreground">{label}</span>
          {value !== undefined ? (
            <span className="text-3xl font-semibold tabular-nums">{value}</span>
          ) : summary.isError ? (
            <span className="text-3xl font-semibold text-muted-foreground">–</span>
          ) : (
            <Skeleton className="h-9 w-16" />
          )}
        </CardContent>
      </Card>
    </Link>
  );
}

/**
 * The figure of a counter from the portal summary. Open is the open statuses together, waiting is what waits for the client,
 * and resolved is the resolved status alone: the same groups the list's filters use (`TICKET_FILTER_STATUSES`).
 */
function counterValue(filter: TicketStatusFilter, summary: PortalSummaryDto): number {
  if (filter === 'open') {
    return summary.open;
  }
  if (filter === 'waiting') {
    return summary.waiting_on_client;
  }
  return summary.by_status.find((item) => item.status === 'resolved')?.count ?? 0;
}
