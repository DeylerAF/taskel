import type {
  AnswerSolution,
  ClientMessageDto,
  ClientMessageList,
  ClientTicketDetailDto,
  ClientTicketList,
  CreateTicket,
  CreateTicketMessage,
  CreateTicketTask,
  SimilarTicketList,
  TaskDto,
  TicketDetailDto,
  TicketKind,
  TicketList,
  TicketMessageDto,
  TicketMessageList,
  TicketPriority,
  TicketStatus,
  UpdateTicket,
  UpdateTicketMessage,
} from '@/types/api';
import { api } from './client';
import { queryString, THREAD_PAGE_SIZE } from './query';

// The `/api/v1/tickets` endpoints of milestone M3. A ticket is addressed by its key (`TK-1001`). The client calls (first
// part) answer the client shapes: a client never receives a staff shape. The staff calls (second part) use the same routes
// and answer the staff shapes: the thread with internal notes and drafts, the assignee and the response times.

/** Filters of `GET /tickets`. `status` takes several values; an empty list keeps every status. */
export type TicketFilters = {
  status?: TicketStatus[];
  kind?: TicketKind;
  priority?: TicketPriority;
  project?: string;
  q?: string;
  unread?: boolean;
  sort?: string;
  limit?: number;
  offset?: number;
};

export function listTickets(filters: TicketFilters): Promise<ClientTicketList> {
  return api<ClientTicketList>(`/api/v1/tickets${queryString(filters)}`);
}

export function getTicket(key: string): Promise<ClientTicketDetailDto> {
  return api<ClientTicketDetailDto>(`/api/v1/tickets/${encodeURIComponent(key)}`);
}

export function createTicket(body: CreateTicket): Promise<ClientTicketDetailDto> {
  return api<ClientTicketDetailDto>('/api/v1/tickets', { method: 'POST', body });
}

/** The only change a client may make to a ticket: `{ status: 'closed' }`. */
export function updateTicket(key: string, body: UpdateTicket): Promise<ClientTicketDetailDto> {
  return api<ClientTicketDetailDto>(`/api/v1/tickets/${encodeURIComponent(key)}`, {
    method: 'PATCH',
    body,
  });
}

/** A client's public message. It is sent at once; the server refuses it on a closed or rejected ticket. */
export function addTicketMessage(
  key: string,
  body: CreateTicketMessage,
): Promise<ClientMessageDto> {
  return api<ClientMessageDto>(`/api/v1/tickets/${encodeURIComponent(key)}/messages`, {
    method: 'POST',
    body,
  });
}

/**
 * The client's answer to the version that message `messageId` offers (docs/solutions.md). A version that no longer waits for an
 * answer is `conflict`.
 */
export function answerSolution(
  key: string,
  messageId: string,
  body: AnswerSolution,
): Promise<ClientTicketDetailDto> {
  return api<ClientTicketDetailDto>(
    `/api/v1/tickets/${encodeURIComponent(key)}/solutions/${encodeURIComponent(messageId)}/answer`,
    { method: 'POST', body },
  );
}

/** Authorizes the release of the version that a client accepted. One that does not wait for it is `conflict`. */
export function authorizeRelease(key: string, messageId: string): Promise<TicketDetailDto> {
  return api<TicketDetailDto>(
    `/api/v1/tickets/${encodeURIComponent(key)}/solutions/${encodeURIComponent(messageId)}/release`,
    { method: 'POST' },
  );
}

/**
 * The page of public sent messages older than `before` (a message id), oldest first, as a client sees them: "Show earlier
 * messages" of the portal (`GET /tickets/{key}/messages`, M4-0S).
 */
export async function listEarlierClientMessages(
  key: string,
  before: string,
): Promise<ClientMessageDto[]> {
  const page = await api<ClientMessageList>(
    `/api/v1/tickets/${encodeURIComponent(key)}/messages${queryString({ before, limit: THREAD_PAGE_SIZE })}`,
  );
  return page.items;
}

/** Marks the ticket read for the caller. Answers 204, which `api` returns as `undefined`. */
export function markTicketRead(key: string): Promise<void> {
  return api<void>(`/api/v1/tickets/${encodeURIComponent(key)}/read`, { method: 'POST' });
}

/** Up to five tickets of the caller's client with a title like `title` (`GET /tickets/similar`). */
export function similarTickets(title: string): Promise<SimilarTicketList> {
  return api<SimilarTicketList>(`/api/v1/tickets/similar${queryString({ title })}`);
}

// Staff calls (milestone M3-E). Staff only: the server answers `forbidden` to a client on each of them.

/** Filters of the staff `GET /tickets`: the client filters, plus the client and the assignee (`me`, `none` or an id). */
export type StaffTicketFilters = TicketFilters & {
  client_id?: string;
  assignee?: string;
};

export function listStaffTickets(filters: StaffTicketFilters): Promise<TicketList> {
  return api<TicketList>(`/api/v1/tickets${queryString(filters)}`);
}

export function getStaffTicket(key: string): Promise<TicketDetailDto> {
  return api<TicketDetailDto>(`/api/v1/tickets/${encodeURIComponent(key)}`);
}

/** A new ticket for a client. Staff give `client_id` and may give `reporter_id`, a user of that client. */
export function createStaffTicket(body: CreateTicket): Promise<TicketDetailDto> {
  return api<TicketDetailDto>('/api/v1/tickets', { method: 'POST', body });
}

/** Any change of a ticket: status, priority, kind, project and assignee (`null` clears the project or the assignee). */
export function updateStaffTicket(key: string, body: UpdateTicket): Promise<TicketDetailDto> {
  return api<TicketDetailDto>(`/api/v1/tickets/${encodeURIComponent(key)}`, {
    method: 'PATCH',
    body,
  });
}

/**
 * A staff message: an internal note, a public reply, or a public draft (`draft: true`). Its visibility is required.
 * The answer is the new message, as staff see it.
 */
export function addStaffMessage(key: string, body: CreateTicketMessage): Promise<TicketMessageDto> {
  return api<TicketMessageDto>(`/api/v1/tickets/${encodeURIComponent(key)}/messages`, {
    method: 'POST',
    body,
  });
}

/**
 * The page of sent messages older than `before` (a message id), oldest first, as staff see them, internal notes included:
 * "Show earlier messages" of the staff ticket view (`GET /tickets/{key}/messages`, M4-0S).
 */
export async function listEarlierMessages(
  key: string,
  before: string,
): Promise<TicketMessageDto[]> {
  const page = await api<TicketMessageList>(
    `/api/v1/tickets/${encodeURIComponent(key)}/messages${queryString({ before, limit: THREAD_PAGE_SIZE })}`,
  );
  return page.items;
}

/** Replaces the text of a draft. Any other message answers `conflict`. */
export function editDraft(
  key: string,
  messageId: string,
  body: UpdateTicketMessage,
): Promise<TicketMessageDto> {
  return api<TicketMessageDto>(
    `/api/v1/tickets/${encodeURIComponent(key)}/messages/${encodeURIComponent(messageId)}`,
    { method: 'PATCH', body },
  );
}

/** Sends a draft to the client: from now on it is a public reply. */
export function sendDraft(key: string, messageId: string): Promise<TicketMessageDto> {
  return api<TicketMessageDto>(
    `/api/v1/tickets/${encodeURIComponent(key)}/messages/${encodeURIComponent(messageId)}/send`,
    { method: 'POST' },
  );
}

/** Discards a draft with its files. Answers 204, which `api` returns as `undefined`. */
export function discardDraft(key: string, messageId: string): Promise<void> {
  return api<void>(
    `/api/v1/tickets/${encodeURIComponent(key)}/messages/${encodeURIComponent(messageId)}`,
    { method: 'DELETE' },
  );
}

/** A task in a project, linked to the ticket. The task needs its own title: the server never copies the ticket's. */
export function createTicketTask(key: string, body: CreateTicketTask): Promise<TaskDto> {
  return api<TaskDto>(`/api/v1/tickets/${encodeURIComponent(key)}/tasks`, {
    method: 'POST',
    body,
  });
}
