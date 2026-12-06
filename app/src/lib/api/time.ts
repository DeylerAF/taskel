import type {
  CreateTimeEntry,
  StartTimer,
  StopTimer,
  TimeEntryDto,
  TimeEntryList,
  UpdateTimeEntry,
} from '@/types/api';
import { api } from './client';
import { queryString } from './query';

// The timer and the time entries of milestone M2 (docs/milestones/M2-work-and-mcp.md, API, and the time rules of
// docs/SPEC.md section 3). Staff only.

/** Filters of `GET /time-entries`. `user_id` is `me` (the default), `all` or a team member's id. */
export type TimeFilters = {
  user_id?: string;
  project?: string;
  task?: string;
  from?: string;
  to?: string;
  limit?: number;
  offset?: number;
};

/** The running timer of the caller, or null when none runs. */
export function getTimer(): Promise<TimeEntryDto | null> {
  return api<TimeEntryDto | null>('/api/v1/timer');
}

export function startTimer(body: StartTimer): Promise<TimeEntryDto> {
  return api<TimeEntryDto>('/api/v1/timer/start', { method: 'POST', body });
}

export function stopTimer(body: StopTimer): Promise<TimeEntryDto> {
  return api<TimeEntryDto>('/api/v1/timer/stop', { method: 'POST', body });
}

export function listTimeEntries(filters: TimeFilters): Promise<TimeEntryList> {
  return api<TimeEntryList>(`/api/v1/time-entries${queryString(filters)}`);
}

export function createTimeEntry(body: CreateTimeEntry): Promise<TimeEntryDto> {
  return api<TimeEntryDto>('/api/v1/time-entries', { method: 'POST', body });
}

/** `PATCH /time-entries/{id}` answers 204: the entry is read again from the list, so nothing comes back. */
export function updateTimeEntry(id: string, body: UpdateTimeEntry): Promise<void> {
  return api<void>(`/api/v1/time-entries/${encodeURIComponent(id)}`, { method: 'PATCH', body });
}

/** Soft-deletes an entry; a running timer is discarded. The answer is 204. */
export function deleteTimeEntry(id: string): Promise<void> {
  return api<void>(`/api/v1/time-entries/${encodeURIComponent(id)}`, { method: 'DELETE' });
}
