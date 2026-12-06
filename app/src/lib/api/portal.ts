import type { PortalProjectList, PortalSummaryDto } from '@/types/api';
import { api } from './client';
import { queryString } from './query';

// The `/api/v1/portal` endpoints of milestone M3-B and M4-A: the active projects of the caller's client, for a new ticket,
// and the counters of its tickets for the home (`/api/v1/portal/summary`).

export function listPortalProjects(
  filters: { limit?: number; offset?: number } = {},
): Promise<PortalProjectList> {
  return api<PortalProjectList>(`/api/v1/portal/projects${queryString(filters)}`);
}

/** The counters of the caller's client: tickets by status, waiting on the client, updated recently and unread. */
export function getPortalSummary(): Promise<PortalSummaryDto> {
  return api<PortalSummaryDto>('/api/v1/portal/summary');
}
