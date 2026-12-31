import type { TicketKind, TicketPriority, TicketStatus } from '@/types/api';
import { normalizeProjectKey } from './work.ts';

// The values of the client portal that its screens share (docs/milestones/M3-tickets.md, App). The server decides what is
// allowed; these lists only order the choices, group the statuses the way a client reads them and set the limits the form
// shows before it sends anything.

/** The kinds of a ticket, in the order the form offers them. */
export const TICKET_KINDS: readonly TicketKind[] = ['bug', 'improvement', 'question'];

/** The priorities of a ticket, from the least urgent to the most urgent. */
export const TICKET_PRIORITIES: readonly TicketPriority[] = ['low', 'medium', 'high', 'urgent'];

/**
 * The filters of the ticket list. A client reads the statuses in these groups, so each one is a set of statuses: `open`
 * is everything still being worked, `waiting` is what waits for the client, `closed` is what is finished without a fix.
 */
export const TICKET_STATUS_FILTERS = ['all', 'open', 'waiting', 'resolved', 'closed'] as const;

export type TicketStatusFilter = (typeof TICKET_STATUS_FILTERS)[number];

/** The statuses each filter sends. `all` sends none, so the server keeps every status. */
export const TICKET_FILTER_STATUSES: Record<TicketStatusFilter, TicketStatus[]> = {
  all: [],
  open: ['new', 'triaged', 'in_progress', 'waiting_client'],
  waiting: ['waiting_client'],
  resolved: ['resolved'],
  closed: ['closed', 'rejected'],
};

/** The limits of the server, in characters (docs/milestones/M3-tickets.md, Rules and M3-A decisions). */
export const TICKET_LIMITS = {
  title: 200,
  description: 50000,
  /** Steps to reproduce, expected behaviour and actual behaviour. */
  behaviour: 20000,
  environment: 5000,
  message: 20000,
} as const;

/** A ticket key as the server writes it: `TK-` and the number, such as `TK-1001`. */
const TICKET_KEY = /^TK-([1-9][0-9]*)$/;

/** The key of a ticket from a search parameter or a typed text, trimmed and uppercased, or null when it is not one. */
export function normalizeTicketKey(value: string | null | undefined): string | null {
  const key = (value ?? '').trim().toUpperCase();
  return TICKET_KEY.test(key) ? key : null;
}

/** The address of a ticket's own page. The key rides in a search parameter, because the export has no dynamic routes. */
export function ticketHref(key: string): string {
  return `/portal/tickets/view/?id=${encodeURIComponent(key)}`;
}

/** A closed or rejected ticket takes no new client message and no new file (the server refuses both). */
export function isTicketClosed(status: TicketStatus): boolean {
  return status === 'closed' || status === 'rejected';
}

// The staff screens (docs/milestones/M3-tickets.md, App, M3-E): the inbox tabs and the address of a ticket for staff.

/** Every status, in the order of the ticket's life: the status select of staff follows it. */
export const TICKET_STATUSES: readonly TicketStatus[] = [
  'new',
  'triaged',
  'in_progress',
  'waiting_client',
  'resolved',
  'closed',
  'rejected',
];

/** The tabs of the staff inbox, in the order they are shown. The first one is the tab a staff member opens first. */
export const STAFF_TICKET_TABS = ['new', 'mine', 'waiting', 'all'] as const;

export type StaffTicketTab = (typeof STAFF_TICKET_TABS)[number];

/**
 * What each tab asks the server for. `new` is the queue of tickets nobody has looked at yet; `mine` is the caller's open
 * tickets; `waiting` is what waits for the client; `all` keeps every status and every assignee.
 */
export const STAFF_TAB_FILTERS: Record<
  StaffTicketTab,
  { statuses: TicketStatus[]; assignee?: 'me' }
> = {
  new: { statuses: ['new'] },
  mine: { statuses: ['new', 'triaged', 'in_progress', 'waiting_client'], assignee: 'me' },
  waiting: { statuses: ['waiting_client'] },
  all: { statuses: [] },
};

/** The address of a ticket's page for staff. The key rides in a search parameter, as on the portal. */
export function staffTicketHref(key: string): string {
  return `/tickets/view/?id=${encodeURIComponent(key)}`;
}

/** The tab title of every page that does not set its own; the same text as `metadata.title` of the root layout. */
export const APP_TITLE = 'Taskel';

/** The browser tab title of a ticket's page: its key, a middle dot between single spaces, and its title as stored. */
export function ticketDocumentTitle(ticket: { key: string; title: string }): string {
  return `${ticket.key} · ${ticket.title}`;
}

/** The filters of the portal's ticket list, as the address holds them. */
export type PortalTicketFilters = {
  status: TicketStatusFilter;
  kind: 'all' | TicketKind;
  project: string;
  q: string;
  unread: boolean;
};

/** The defaults: every status, every kind, every project, no search, every ticket. */
export const PORTAL_TICKET_FILTER_DEFAULTS: PortalTicketFilters = {
  status: 'all',
  kind: 'all',
  project: 'all',
  q: '',
  unread: false,
};

/** The filters an address holds. A value it holds wrong is read as the default. */
export function readPortalTicketFilters(params: URLSearchParams): PortalTicketFilters {
  const status = params.get('status') ?? '';
  const kind = params.get('kind') ?? '';
  return {
    status: (TICKET_STATUS_FILTERS as readonly string[]).includes(status)
      ? (status as TicketStatusFilter)
      : 'all',
    kind: (TICKET_KINDS as readonly string[]).includes(kind) ? (kind as TicketKind) : 'all',
    project: normalizeProjectKey(params.get('project')) ?? 'all',
    q: (params.get('q') ?? '').trim(),
    unread: params.get('unread') === '1',
  };
}

/** The query string of the filters, without `?`: only non-defaults, in a fixed order, keeping the other parameters of `base`. */
export function portalTicketFiltersQuery(
  filters: PortalTicketFilters,
  base?: URLSearchParams,
): string {
  const out = new URLSearchParams();
  if (filters.status !== 'all') out.set('status', filters.status);
  if (filters.kind !== 'all') out.set('kind', filters.kind);
  if (filters.project !== 'all') out.set('project', filters.project);
  if (filters.q !== '') out.set('q', filters.q);
  if (filters.unread) out.set('unread', '1');
  if (base) {
    const own = ['status', 'kind', 'project', 'q', 'unread'];
    for (const [name, value] of base) {
      if (!own.includes(name)) out.append(name, value);
    }
  }
  return out.toString();
}
