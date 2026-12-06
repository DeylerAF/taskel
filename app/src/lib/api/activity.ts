import type { ActivityList, Via } from '@/types/api';
import { api } from './client';
import { queryString } from './query';

// `GET /api/v1/activity` (milestone M1 log, with the filters of milestone M2). Staff only.

/** Filters of `GET /activity`. They combine. `entity_key` is a task key: its rows and the rows of its time entries. */
export type ActivityFilters = {
  entity_type?: string;
  actor_id?: string;
  via?: Via;
  entity_key?: string;
  limit?: number;
  offset?: number;
};

export function listActivity(filters: ActivityFilters): Promise<ActivityList> {
  return api<ActivityList>(`/api/v1/activity${queryString(filters)}`);
}
