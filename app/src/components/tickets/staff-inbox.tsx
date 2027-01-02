'use client';

import Link from 'next/link';
import { Plus } from 'lucide-react';
import { Tabs } from 'radix-ui';
import { useState } from 'react';
import { PageHeader } from '@/components/common/page-header';
import { StaffTicketTable } from '@/components/tickets/staff-ticket-table';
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
import { useClients } from '@/hooks/use-clients';
import { useDebouncedValue } from '@/hooks/use-debounced-value';
import { useProjects } from '@/hooks/use-projects';
import { useStaffTicketList } from '@/hooks/use-tickets';
import type { StaffTicketFilters } from '@/lib/api/tickets';
import { errorMessageKey } from '@/lib/api/errors';
import { useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import {
  STAFF_TICKET_TAB_LABEL_KEYS,
  TICKET_KIND_LABEL_KEYS,
  TICKET_PRIORITY_LABEL_KEYS,
} from '@/lib/labels';
import {
  STAFF_TAB_FILTERS,
  STAFF_TICKET_TABS,
  TICKET_KINDS,
  TICKET_PRIORITIES,
  type StaffTicketTab,
} from '@/lib/tickets';
import { isOneOf } from '@/lib/validation';
import type { TicketKind, TicketPriority } from '@/types/api';

/** The filters the page keeps across the tabs. The tab itself sets the statuses and the assignee. */
type InboxFilters = Pick<
  StaffTicketFilters,
  'kind' | 'priority' | 'project' | 'client_id' | 'q' | 'unread'
>;

/**
 * `/tickets/`: the staff inbox (docs/milestones/M3-tickets.md, App). The tabs say which tickets are listed (new, mine,
 * waiting on the client, all); the filters narrow any of them. Unread tickets carry their mark, and a new ticket for a
 * client starts from the button of the header.
 */
export function StaffInbox() {
  const t = useT();
  const [tab, setTab] = useState<StaffTicketTab>('new');
  const [search, setSearch] = useState('');
  const [kind, setKind] = useState<'all' | TicketKind>('all');
  const [priority, setPriority] = useState<'all' | TicketPriority>('all');
  const [project, setProject] = useState('all');
  const [client, setClient] = useState('all');
  const [onlyUnread, setOnlyUnread] = useState(false);
  const canWork = useCan()('tickets_work');
  const query = useDebouncedValue(search.trim(), 300);

  const clients = useClients({ limit: 200 });
  const projects = useProjects({ archived: false, limit: 200 });
  const filters: InboxFilters = {
    kind: kind === 'all' ? undefined : kind,
    priority: priority === 'all' ? undefined : priority,
    project: project === 'all' ? undefined : project,
    client_id: client === 'all' ? undefined : client,
    q: query === '' ? undefined : query,
    unread: onlyUnread ? true : undefined,
  };
  const narrowed =
    kind !== 'all' ||
    priority !== 'all' ||
    project !== 'all' ||
    client !== 'all' ||
    query !== '' ||
    onlyUnread;

  return (
    <div className="flex w-full flex-col gap-6">
      <PageHeader
        title={t('tickets.title')}
        description={t('tickets.description')}
        actions={
          canWork ? (
            <Button asChild>
              <Link href="/tickets/new/">
                <Plus />
                {t('tickets.new')}
              </Link>
            </Button>
          ) : undefined
        }
      />

      <Tabs.Root
        value={tab}
        onValueChange={(next) => {
          if (isOneOf(STAFF_TICKET_TABS, next)) {
            setTab(next);
          }
        }}
        className="flex flex-col gap-6"
      >
        <Tabs.List
          aria-label={t('tickets.views')}
          className="flex flex-wrap gap-1 border-b border-border"
        >
          {STAFF_TICKET_TABS.map((item) => (
            <Tabs.Trigger
              key={item}
              value={item}
              className="-mb-px border-b-2 border-transparent px-3 py-2 text-sm font-medium whitespace-nowrap text-muted-foreground transition-colors hover:text-foreground data-[state=active]:border-primary data-[state=active]:text-foreground"
            >
              {t(STAFF_TICKET_TAB_LABEL_KEYS[item])}
            </Tabs.Trigger>
          ))}
        </Tabs.List>

        <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-end xl:flex-nowrap xl:gap-2">
          <div className="flex min-w-0 flex-col gap-2 sm:w-64 xl:w-48">
            <Label htmlFor="inbox-search">{t('filter.search')}</Label>
            <Input
              id="inbox-search"
              type="search"
              value={search}
              placeholder={t('tickets.searchPlaceholder')}
              onChange={(event) => setSearch(event.target.value)}
            />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="inbox-client">{t('common.client')}</Label>
            <Select value={client} onValueChange={setClient}>
              <SelectTrigger id="inbox-client" className="w-full sm:w-56 xl:w-42">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">{t('filter.allClients')}</SelectItem>
                {(clients.data?.items ?? []).map((item) => (
                  <SelectItem key={item.id} value={item.id}>
                    {item.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="inbox-project">{t('common.project')}</Label>
            <Select value={project} onValueChange={setProject}>
              <SelectTrigger id="inbox-project" className="w-full sm:w-52 xl:w-43">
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
          <div className="flex flex-col gap-2">
            <Label htmlFor="inbox-kind">{t('common.type')}</Label>
            <Select
              value={kind}
              onValueChange={(next) => {
                if (next === 'all' || isOneOf(TICKET_KINDS, next)) {
                  setKind(next);
                }
              }}
            >
              <SelectTrigger id="inbox-kind" className="w-full sm:w-44 xl:w-36">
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
            <Label htmlFor="inbox-priority">{t('tasks.priorityLabel')}</Label>
            <Select
              value={priority}
              onValueChange={(next) => {
                if (next === 'all' || isOneOf(TICKET_PRIORITIES, next)) {
                  setPriority(next);
                }
              }}
            >
              <SelectTrigger id="inbox-priority" className="w-full sm:w-52 xl:w-32">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">{t('tickets.allPriorities')}</SelectItem>
                {TICKET_PRIORITIES.map((item) => (
                  <SelectItem key={item} value={item}>
                    {t(TICKET_PRIORITY_LABEL_KEYS[item])}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <div className="flex shrink-0 items-center gap-2 sm:pb-2">
            <Switch id="inbox-unread" checked={onlyUnread} onCheckedChange={setOnlyUnread} />
            <Label htmlFor="inbox-unread">{t('portal.onlyUnread')}</Label>
          </div>
        </div>

        {STAFF_TICKET_TABS.map((item) => (
          <Tabs.Content key={item} value={item} className="flex flex-col gap-4 outline-none">
            <InboxList view={item} filters={filters} narrowed={narrowed} />
          </Tabs.Content>
        ))}
      </Tabs.Root>
    </div>
  );
}

/** The rows of one tab. Radix mounts only the open tab, so only its list is asked for. */
function InboxList({
  view,
  filters,
  narrowed,
}: {
  view: StaffTicketTab;
  filters: InboxFilters;
  narrowed: boolean;
}) {
  const t = useT();
  const scope = STAFF_TAB_FILTERS[view];
  const tickets = useStaffTicketList({
    ...filters,
    status: scope.statuses,
    assignee: scope.assignee,
    sort: '-updated_at',
    limit: 200,
  });
  const items = tickets.data?.items ?? [];

  return (
    <>
      {tickets.isPending ? <Skeleton className="h-48 w-full" /> : null}
      {tickets.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {t(errorMessageKey(tickets.error))}
        </p>
      ) : null}
      {tickets.isSuccess && items.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t(narrowed ? 'common.noResults' : 'tickets.empty')}
        </p>
      ) : null}
      {items.length > 0 ? <StaffTicketTable items={items} /> : null}
      {tickets.isSuccess && tickets.data.total > items.length ? (
        <p className="text-sm text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: tickets.data.total })}
        </p>
      ) : null}
    </>
  );
}
