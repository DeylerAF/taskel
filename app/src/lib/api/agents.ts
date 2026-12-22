import type {
  AgentDto,
  AgentList,
  CreateAgent,
  CreatedAgent,
  IssueAgentToken,
  UpdateAgent,
} from '@/types/api';
import { api } from './client';
import { queryString } from './query';

// The `/api/v1/admin/agents` endpoints (docs/agents.md). Administrators with a session only; every other caller gets
// `forbidden`. An agent's token comes back only in the answers of `createAgent` and `newAgentToken`.

const path = (id: string) => `/api/v1/admin/agents/${encodeURIComponent(id)}`;

/** The agents, one page of at most 200 (the server's limit). */
export function listAgents(): Promise<AgentList> {
  return api<AgentList>(`/api/v1/admin/agents${queryString({ limit: 200 })}`);
}

/** Creates an agent. The answer holds its token, this one time. */
export function createAgent(body: CreateAgent): Promise<CreatedAgent> {
  return api<CreatedAgent>('/api/v1/admin/agents', { method: 'POST', body });
}

export function updateAgent(id: string, body: UpdateAgent): Promise<AgentDto> {
  return api<AgentDto>(path(id), { method: 'PATCH', body });
}

/** Gives an agent a new token and revokes the one it had. The answer holds the token, this one time. */
export function newAgentToken(id: string, body: IssueAgentToken): Promise<CreatedAgent> {
  return api<CreatedAgent>(`${path(id)}/token`, { method: 'POST', body });
}

/** Revokes an agent's token: it stops acting until it gets a new one. */
export function revokeAgentToken(id: string): Promise<void> {
  return api<void>(`${path(id)}/token`, { method: 'DELETE' });
}
