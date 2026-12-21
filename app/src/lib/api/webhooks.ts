import type {
  CreatedWebhook,
  CreateWebhook,
  UpdateWebhook,
  WebhookDeliveryDto,
  WebhookDeliveryList,
  WebhookDto,
  WebhookList,
} from '@/types/api';
import { api } from './client';
import { queryString } from './query';

// The `/api/v1/admin/webhooks` endpoints (docs/webhooks.md). Administrators with a session only; every other caller gets
// `forbidden`. The signing secret comes back only in the answer of `createWebhook`.

const path = (id: string) => `/api/v1/admin/webhooks/${encodeURIComponent(id)}`;

/** The webhooks, one page of at most 200 (the server's limit). */
export function listWebhooks(): Promise<WebhookList> {
  return api<WebhookList>(`/api/v1/admin/webhooks${queryString({ limit: 200 })}`);
}

/** Adds a webhook. The answer holds its secret, this one time. */
export function createWebhook(body: CreateWebhook): Promise<CreatedWebhook> {
  return api<CreatedWebhook>('/api/v1/admin/webhooks', { method: 'POST', body });
}

export function updateWebhook(id: string, body: UpdateWebhook): Promise<WebhookDto> {
  return api<WebhookDto>(path(id), { method: 'PATCH', body });
}

/** Removes a webhook and its deliveries. */
export function removeWebhook(id: string): Promise<void> {
  return api<void>(path(id), { method: 'DELETE' });
}

/** The newest deliveries of a webhook. */
export function listWebhookDeliveries(id: string): Promise<WebhookDeliveryList> {
  return api<WebhookDeliveryList>(`${path(id)}/deliveries${queryString({ limit: 50 })}`);
}

/** Sends a finished delivery again. The server answers `conflict` for one that still waits. */
export function resendWebhookDelivery(id: string, delivery: string): Promise<WebhookDeliveryDto> {
  return api<WebhookDeliveryDto>(`${path(id)}/deliveries/${encodeURIComponent(delivery)}/resend`, {
    method: 'POST',
  });
}
