import type { MessageKey } from '@/lib/i18n/i18n-provider';
import type { Locale } from '@/lib/i18n/locales';
import type {
  SessionVia,
  TaskKind,
  TaskPriority,
  TaskStatus,
  TicketKind,
  TicketPriority,
  TicketStatus,
  UserKind,
  UserRole,
  Via,
} from '@/types/api';
import type { StatusFilter } from '@/lib/accounts';
import type { StaffTicketTab, TicketStatusFilter } from '@/lib/tickets';

// Translation keys of the labels that more than one screen shows.

export const TASK_STATUS_LABEL_KEYS: Record<TaskStatus, MessageKey> = {
  backlog: 'tasks.status.backlog',
  todo: 'tasks.status.todo',
  in_progress: 'tasks.status.inProgress',
  in_review: 'tasks.status.inReview',
  done: 'tasks.status.done',
  canceled: 'tasks.status.canceled',
};

export const TASK_PRIORITY_LABEL_KEYS: Record<TaskPriority, MessageKey> = {
  low: 'tasks.priority.low',
  medium: 'tasks.priority.medium',
  high: 'tasks.priority.high',
  urgent: 'tasks.priority.urgent',
};

export const TASK_KIND_LABEL_KEYS: Record<TaskKind, MessageKey> = {
  task: 'tasks.kind.task',
  bug: 'tasks.kind.bug',
  improvement: 'tasks.kind.improvement',
};

/** The channel of a request: the badge of an activity row and the channel filter. */
export const CHANNEL_LABEL_KEYS: Record<Via, MessageKey> = {
  web: 'via.web',
  desktop: 'via.desktop',
  api: 'via.api',
  mcp: 'via.mcp',
  assistant: 'via.assistant',
  system: 'via.system',
};

/** The kinds of object the activity log names (`entity_type`). */
export const ENTITY_TYPE_LABEL_KEYS: Record<string, MessageKey | undefined> = {
  project: 'activity.entity.project',
  task: 'activity.entity.task',
  time_entry: 'activity.entity.timeEntry',
  user: 'activity.entity.user',
  client: 'activity.entity.client',
  token: 'activity.entity.token',
  ticket: 'activity.entity.ticket',
  model_connection: 'activity.entity.modelConnection',
  assistant: 'activity.entity.assistant',
  webhook: 'activity.entity.webhook',
  agent: 'activity.entity.agent',
  profile: 'activity.entity.profile',
};

/** The action of an activity row, as a sentence. An action this list does not know is shown as its code. */
export const ACTIVITY_ACTION_LABEL_KEYS: Partial<Record<string, MessageKey>> = {
  'project.created': 'activity.action.project.created',
  'project.updated': 'activity.action.project.updated',
  'task.created': 'activity.action.task.created',
  'task.updated': 'activity.action.task.updated',
  'task.commented': 'activity.action.task.commented',
  'time.started': 'activity.action.time.started',
  'time.stopped': 'activity.action.time.stopped',
  'time.logged': 'activity.action.time.logged',
  'time.updated': 'activity.action.time.updated',
  'time.deleted': 'activity.action.time.deleted',
  'user.created': 'activity.action.user.created',
  'user.updated': 'activity.action.user.updated',
  'user.invited': 'activity.action.user.invited',
  'user.activated': 'activity.action.user.activated',
  'user.deactivated': 'activity.action.user.deactivated',
  'client.created': 'activity.action.client.created',
  'client.updated': 'activity.action.client.updated',
  'token.created': 'activity.action.token.created',
  'token.revoked': 'activity.action.token.revoked',
  'auth.login': 'activity.action.auth.login',
  'auth.login_failed': 'activity.action.auth.loginFailed',
  'auth.password_changed': 'activity.action.auth.passwordChanged',
  'ticket.created': 'activity.action.ticket.created',
  'ticket.updated': 'activity.action.ticket.updated',
  'ticket.message_added': 'activity.action.ticket.messageAdded',
  'ticket.draft_created': 'activity.action.ticket.draftCreated',
  'ticket.draft_sent': 'activity.action.ticket.draftSent',
  'ticket.draft_discarded': 'activity.action.ticket.draftDiscarded',
  'ticket.attachment_added': 'activity.action.ticket.attachmentAdded',
  'ticket.task_created': 'activity.action.ticket.taskCreated',
  'ticket.solution_accepted': 'activity.action.ticket.solutionAccepted',
  'ticket.solution_rejected': 'activity.action.ticket.solutionRejected',
  'ticket.release_authorized': 'activity.action.ticket.releaseAuthorized',
  'model_connection.created': 'activity.action.modelConnection.created',
  'model_connection.updated': 'activity.action.modelConnection.updated',
  'model_connection.removed': 'activity.action.modelConnection.removed',
  'model_connection.tested': 'activity.action.modelConnection.tested',
  'assistant.updated': 'activity.action.assistant.updated',
  'webhook.created': 'activity.action.webhook.created',
  'webhook.updated': 'activity.action.webhook.updated',
  'webhook.removed': 'activity.action.webhook.removed',
  'webhook.delivery_resent': 'activity.action.webhook.deliveryResent',
  'profile.created': 'activity.action.profile.created',
  'profile.updated': 'activity.action.profile.updated',
  'profile.deleted': 'activity.action.profile.deleted',
  'agent.created': 'activity.action.agent.created',
  'agent.updated': 'activity.action.agent.updated',
  'agent.token_issued': 'activity.action.agent.tokenIssued',
  'agent.token_revoked': 'activity.action.agent.tokenRevoked',
};

export const LANGUAGE_LABEL_KEYS: Record<Locale, MessageKey> = {
  es: 'language.es',
  en: 'language.en',
};

export const ROLE_LABEL_KEYS: Record<UserRole, MessageKey> = {
  admin: 'role.admin',
  member: 'role.member',
  client_admin: 'role.clientAdmin',
  client_user: 'role.clientUser',
};

export const KIND_LABEL_KEYS: Record<UserKind, MessageKey> = {
  staff: 'kind.staff',
  client: 'kind.client',
};

export const VIA_LABEL_KEYS: Record<SessionVia, MessageKey> = {
  web: 'sessions.via.web',
  desktop: 'sessions.via.desktop',
};

export const STATUS_FILTER_LABEL_KEYS: Record<StatusFilter, MessageKey> = {
  all: 'filter.all',
  active: 'filter.active',
  inactive: 'filter.inactive',
};

// The client portal's words for tickets. A client reads the statuses in its own terms, so they are not the staff labels.
// The priorities are the task priorities' words, which the portal shares.

export const TICKET_STATUS_LABEL_KEYS: Record<TicketStatus, MessageKey> = {
  new: 'portal.status.new',
  triaged: 'portal.status.triaged',
  in_progress: 'portal.status.inProgress',
  waiting_client: 'portal.status.waitingClient',
  resolved: 'portal.status.resolved',
  closed: 'portal.status.closed',
  rejected: 'portal.status.rejected',
};

export const TICKET_KIND_LABEL_KEYS: Record<TicketKind, MessageKey> = {
  bug: 'portal.kind.bug',
  improvement: 'portal.kind.improvement',
  question: 'portal.kind.question',
};

export const TICKET_PRIORITY_LABEL_KEYS: Record<TicketPriority, MessageKey> = {
  low: 'tasks.priority.low',
  medium: 'tasks.priority.medium',
  high: 'tasks.priority.high',
  urgent: 'tasks.priority.urgent',
};

export const TICKET_FILTER_LABEL_KEYS: Record<TicketStatusFilter, MessageKey> = {
  all: 'portal.filter.all',
  open: 'portal.filter.open',
  waiting: 'portal.filter.waiting',
  resolved: 'portal.filter.resolved',
  closed: 'portal.filter.closed',
};

// The staff's words for tickets: the statuses as the team works with them, and the tabs of the inbox.

export const STAFF_TICKET_STATUS_LABEL_KEYS: Record<TicketStatus, MessageKey> = {
  new: 'tickets.status.new',
  triaged: 'tickets.status.triaged',
  in_progress: 'tickets.status.inProgress',
  waiting_client: 'tickets.status.waitingClient',
  resolved: 'tickets.status.resolved',
  closed: 'tickets.status.closed',
  rejected: 'tickets.status.rejected',
};

export const STAFF_TICKET_TAB_LABEL_KEYS: Record<StaffTicketTab, MessageKey> = {
  new: 'tickets.tab.new',
  mine: 'tickets.tab.mine',
  waiting: 'tickets.tab.waiting',
  all: 'tickets.tab.all',
};
