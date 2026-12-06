import type {
  ConnectionTest,
  CreateModelConnection,
  ModelConnectionDto,
  ModelConnectionList,
  UpdateModelConnection,
} from '@/types/api';
import { api } from './client';
import { queryString } from './query';

// The `/api/v1/admin/model-connections` endpoints (milestone M6-S, docs/milestones/M6-assistant.md, API). Administrators with a
// session only; every other caller gets `forbidden`. A key goes out in a request body and never comes back: an answer carries
// the key's last four characters and the date it was set. The callers that send a key do not use a TanStack mutation, because
// a mutation keeps its variables in the cache (see `components/administration/connection-dialogs.tsx`).

/** The connections, one page of at most 200 (the server's limit). */
export function listModelConnections(): Promise<ModelConnectionList> {
  return api<ModelConnectionList>(`/api/v1/admin/model-connections${queryString({ limit: 200 })}`);
}

/** Adds a connection. The answer is the connection without its key. */
export function createModelConnection(body: CreateModelConnection): Promise<ModelConnectionDto> {
  return api<ModelConnectionDto>('/api/v1/admin/model-connections', { method: 'POST', body });
}

/** Changes a connection. The panel sends only the key, to replace it, or only the label. */
export function updateModelConnection(
  id: string,
  body: UpdateModelConnection,
): Promise<ModelConnectionDto> {
  return api<ModelConnectionDto>(`/api/v1/admin/model-connections/${encodeURIComponent(id)}`, {
    method: 'PATCH',
    body,
  });
}

/**
 * Tests a connection: one request to its provider's model list, answered as a classification and the models the key can use.
 * The provider's own answer is never returned, and the test sends no key, so it is an ordinary call.
 */
export function testModelConnection(id: string): Promise<ConnectionTest> {
  return api<ConnectionTest>(`/api/v1/admin/model-connections/${encodeURIComponent(id)}/test`, {
    method: 'POST',
  });
}

/** Removes a connection. The server refuses it while the assistant uses it (`conflict`). */
export function removeModelConnection(id: string): Promise<void> {
  return api<void>(`/api/v1/admin/model-connections/${encodeURIComponent(id)}`, {
    method: 'DELETE',
  });
}
