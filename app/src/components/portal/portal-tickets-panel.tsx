'use client';

import Link from 'next/link';
import { Plus } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { PageHeader } from '@/components/common/page-header';
import { TicketTable } from '@/components/portal/ticket-table';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { Skeleton } from '@/components/ui/skeleton';
import { Switch } from '@/components/ui/switch';
import { usePortalTicketFilters } from '@/hooks/use-portal-ticket-filters';
import { usePortalProjects } from '@/hooks/use-portal';
import { useTicketList } from '@/hooks/use-tickets';
import { errorMessageKey } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { TICKET_FILTER_LABEL_KEYS, TICKET_KIND_LABEL_KEYS } from '@/lib/labels';
import { TICKET_FILTER_STATUSES, TICKET_KINDS, TICKET_STATUS_FILTERS } from '@/lib/tickets';
import { isOneOf } from '@/lib/validation';

/**
 * `/portal/tickets/`: the tickets of the client, with filters and unread marks (docs/milestones/M3-tickets.md, App). The
 * filters live in the address (`status`, `kind`, `project`, `q`, `unread=1`), so Back from a ticket restores them.
 * Renders inside a `<Suspense>` boundary (static export).
 */
export function PortalTicketsPanel() {
  const t = useT();
  const { filters, update } = usePortalTicketFilters();
  const { status, kind, project, unread: onlyUnread } = filters;
  const [search, setSearch] = useState(filters.q);
  // The trimmed search the list query sends: it follows the box after 300 ms of rest.
  const [query, setQuery] = useState(filters.q);
  const [writtenQ, setWrittenQ] = useState<string | null>(null);
  const latest = useRef({ q: filters.q, update });
  useEffect(() => {
    latest.current = { q: filters.q, update };
  });
  useEffect(() => {
    // The address follows the box only after 300 ms without a key.
    const text = search.trim();
    const id = setTimeout(() => {
      setQuery(text);
      if (text !== latest.current.q) {
        setWrittenQ(text);
        latest.current.update({ q: text });
      }
    }, 300);
    return () => clearTimeout(id);
  }, [search]);
  // The address changed under the panel (navigation link, Back/Forward): the search box follows it.
  const [seenQ, setSeenQ] = useState(filters.q);
  if (seenQ !== filters.q) {
    setSeenQ(filters.q);
    // A change this panel wrote itself must not overwrite what was typed meanwhile.
    if (filters.q !== writtenQ && filters.q !== search.trim()) setSearch(filters.q);
    setQuery(filters.q);
    setWrittenQ(null);
  }

  const projects = usePortalProjects();
  const tickets = useTicketList({
    status: TICKET_FILTER_STATUSES[status],
    kind: kind === 'all' ? undefined : kind,
    project: project === 'all' ? undefined : project,
    q: query === '' ? undefined : query,
    unread: onlyUnread ? true : undefined,
    sort: '-updated_at',
    limit: 200,
  });
  const items = tickets.data?.items ?? [];
  const filtered =
    status !== 'all' || kind !== 'all' || project !== 'all' || query !== '' || onlyUnread;

  return (
    <div className="flex w-full flex-col gap-6">
      <PageHeader
        title={t('portal.ticketsTitle')}
        description={t('portal.ticketsDescription')}
        actions={
          <Button asChild>
            <Link href="/portal/tickets/new/">
              <Plus />
              {t('portal.newTicket')}
            </Link>
          </Button>
        }
      />

      <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-end">
        <div className="flex flex-col gap-2 sm:w-64">
          <Label htmlFor="tickets-search">{t('filter.search')}</Label>
          <Input
            id="tickets-search"
            type="search"
            value={search}
            placeholder={t('portal.searchPlaceholder')}
            onChange={(event) => setSearch(event.target.value)}
          />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="tickets-status">{t('common.status')}</Label>
          <Select
            value={status}
            onValueChange={(next) => {
              if (isOneOf(TICKET_STATUS_FILTERS, next)) {
                update({ status: next });
              }
            }}
          >
            <SelectTrigger id="tickets-status" className="w-full sm:w-56">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {TICKET_STATUS_FILTERS.map((item) => (
                <SelectItem key={item} value={item}>
                  {t(TICKET_FILTER_LABEL_KEYS[item])}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="tickets-kind">{t('common.type')}</Label>
          <Select
            value={kind}
            onValueChange={(next) => {
              if (next === 'all' || isOneOf(TICKET_KINDS, next)) {
                update({ kind: next });
              }
            }}
          >
            <SelectTrigger id="tickets-kind" className="w-full sm:w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('portal.allKinds')}</SelectItem>
              {TICKET_KINDS.map((item) => (
                <SelectItem key={item} value={item}>
                  {t(TICKET_KIND_LABEL_KEYS[item])}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="tickets-project">{t('common.project')}</Label>
          <Select value={project} onValueChange={(next) => update({ project: next })}>
            <SelectTrigger id="tickets-project" className="w-full sm:w-52">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('filter.allProjects')}</SelectItem>
              {(projects.data?.items ?? []).map((item) => (
                <SelectItem key={item.key} value={item.key}>
                  {item.key} · {item.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex items-center gap-2 sm:pb-2">
          <Switch
            id="tickets-unread"
            checked={onlyUnread}
            onCheckedChange={(next) => update({ unread: next })}
          />
          <Label htmlFor="tickets-unread">{t('portal.onlyUnread')}</Label>
        </div>
      </div>

      {tickets.isPending ? <Skeleton className="h-48 w-full" /> : null}
      {tickets.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {t(errorMessageKey(tickets.error))}
        </p>
      ) : null}
      {tickets.isSuccess && items.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t(filtered ? 'common.noResults' : 'portal.noTickets')}
        </p>
      ) : null}
      {items.length > 0 ? <TicketTable items={items} /> : null}
      {tickets.isSuccess && tickets.data.total > items.length ? (
        <p className="text-sm text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: tickets.data.total })}
        </p>
      ) : null}
    </div>
  );
}
