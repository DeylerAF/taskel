import type { MessageKey } from '@/lib/i18n/i18n-provider';
import type { DeliveryError, DeliveryState, WebhookEvent } from '@/types/api';

// The words of the webhooks panel (docs/webhooks.md). The server decides every rule and checks it again.

/** The events, in the order the form offers them. */
export const WEBHOOK_EVENTS: readonly WebhookEvent[] = [
  'ticket.created',
  'ticket.commented',
  'ticket.status_changed',
  'ticket.assigned',
  'ticket.solution_accepted',
  'ticket.solution_rejected',
  'ticket.release_authorized',
  'task.created',
  'task.updated',
  'task.commented',
];

export const WEBHOOK_EVENT_LABEL_KEYS: Record<WebhookEvent, MessageKey> = {
  'ticket.created': 'webhooks.event.ticketCreated',
  'ticket.commented': 'webhooks.event.ticketCommented',
  'ticket.status_changed': 'webhooks.event.ticketStatusChanged',
  'ticket.assigned': 'webhooks.event.ticketAssigned',
  'ticket.solution_accepted': 'webhooks.event.ticketSolutionAccepted',
  'ticket.solution_rejected': 'webhooks.event.ticketSolutionRejected',
  'ticket.release_authorized': 'webhooks.event.ticketReleaseAuthorized',
  'task.created': 'webhooks.event.taskCreated',
  'task.updated': 'webhooks.event.taskUpdated',
  'task.commented': 'webhooks.event.taskCommented',
};

export const DELIVERY_STATE_LABEL_KEYS: Record<DeliveryState, MessageKey> = {
  pending: 'webhooks.state.pending',
  delivered: 'webhooks.state.delivered',
  failed: 'webhooks.state.failed',
};

export const DELIVERY_ERROR_LABEL_KEYS: Record<DeliveryError, MessageKey> = {
  status: 'webhooks.error.status',
  timeout: 'webhooks.error.timeout',
  unreachable: 'webhooks.error.unreachable',
  address_refused: 'webhooks.error.addressRefused',
  secret_unreadable: 'webhooks.error.secretUnreadable',
};
