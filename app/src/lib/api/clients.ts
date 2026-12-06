import type { ClientDto, ClientList, CreateClient, UpdateClient } from '@/types/api';
import { api } from './client';
import { queryString } from './query';

// The `/api/v1/clients` endpoints of milestone M1 (docs/milestones/M1-identity.md, API). Staff only: a client user never
// lists clients, and a client admin gets `forbidden` for its own client here (its client arrives in `/auth/me`).

/** Filters of `GET /clients`. Each one is optional, and they combine. */
export type ClientFilters = {
  q?: string;
  active?: boolean;
  limit?: number;
  offset?: number;
};

export function listClients(filters: ClientFilters): Promise<ClientList> {
  return api<ClientList>(`/api/v1/clients${queryString(filters)}`);
}

export function getClient(id: string): Promise<ClientDto> {
  return api<ClientDto>(`/api/v1/clients/${encodeURIComponent(id)}`);
}

export function createClient(body: CreateClient): Promise<ClientDto> {
  return api<ClientDto>('/api/v1/clients', { method: 'POST', body });
}

export function updateClient(id: string, body: UpdateClient): Promise<ClientDto> {
  return api<ClientDto>(`/api/v1/clients/${encodeURIComponent(id)}`, { method: 'PATCH', body });
}
