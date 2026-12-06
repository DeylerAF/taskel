'use client';

import Link from 'next/link';
import { useSearchParams } from 'next/navigation';
import { Plus } from 'lucide-react';
import { useState } from 'react';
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
import { useDebouncedValue } from '@/hooks/use-debounced-value';
import { usePortalProjects } from '@/hooks/use-portal';
import { useTicketList } from '@/hooks/use-tickets';
import { errorMessageKey } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { TICKET_FILTER_LABEL_KEYS, TICKET_KIND_LABEL_KEYS } from '@/lib/labels';
import {
  TICKET_FILTER_STATUSES,
  TICKET_KINDS,
  TICKET_STATUS_FILTERS,
  type TicketStatusFilter,
} from '@/lib/tickets';
import { isOneOf } from '@/lib/validation';
import type { TicketKind } from '@/types/api';

/**
 * `/portal/tickets/`: the tickets of the client, with filters and unread marks (docs/milestones/M3-tickets.md, App). The
 * status can come from the home's counters in the address (`?status=waiting`); after that the filters live on the page.
 * Renders inside a `<Suspense>` boundary (static export).
 */
export function PortalTicketsPanel() {
  const t = useT();
  const params = useSearchParams();
  const [status, setStatus] = useState<TicketStatusFilter>(() => {
    const given = params.get('status') ?? '';
    return isOneOf(TICKET_STATUS_FILTERS, given) ? given : 'all';
  });
  const [kind, setKind] = useState<'all' | TicketKind>('all');
  const [project, setProject] = useState('all');
  const [search, setSearch] = useState('');
  const [onlyUnread, setOnlyUnread] = useState(false);
  const query = useDebouncedValue(search.trim(), 300);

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
                setStatus(next);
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
                setKind(next);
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
          <Select value={project} onValueChange={setProject}>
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
          <Switch id="tickets-unread" checked={onlyUnread} onCheckedChange={setOnlyUnread} />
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
