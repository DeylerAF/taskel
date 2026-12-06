import type {
  CreateTask,
  CreateTaskComment,
  TaskCommentDto,
  TaskCommentList,
  TaskDetailDto,
  TaskDto,
  TaskKind,
  TaskList,
  TaskPriority,
  TaskStatus,
  UpdateTask,
} from '@/types/api';
import { api } from './client';
import { queryString, THREAD_PAGE_SIZE } from './query';

// The `/api/v1/tasks` endpoints of milestone M2 (docs/milestones/M2-work-and-mcp.md, API). Staff only. A task is addressed
// by its key (`WEB-12`).

/** Filters of `GET /tasks`. `status` takes several values; `assignee` is `me`, `none` or a team member's id. */
export type TaskFilters = {
  project?: string;
  status?: TaskStatus[];
  assignee?: string;
  priority?: TaskPriority;
  kind?: TaskKind;
  q?: string;
  due_before?: string;
  updated_since?: string;
  sort?: string;
  limit?: number;
  offset?: number;
};

export function listTasks(filters: TaskFilters): Promise<TaskList> {
  return api<TaskList>(`/api/v1/tasks${queryString(filters)}`);
}

export function getTask(key: string): Promise<TaskDetailDto> {
  return api<TaskDetailDto>(`/api/v1/tasks/${encodeURIComponent(key)}`);
}

export function createTask(body: CreateTask): Promise<TaskDto> {
  return api<TaskDto>('/api/v1/tasks', { method: 'POST', body });
}

export function updateTask(key: string, body: UpdateTask): Promise<TaskDetailDto> {
  return api<TaskDetailDto>(`/api/v1/tasks/${encodeURIComponent(key)}`, {
    method: 'PATCH',
    body,
  });
}

export function addTaskComment(key: string, body: CreateTaskComment): Promise<TaskCommentDto> {
  return api<TaskCommentDto>(`/api/v1/tasks/${encodeURIComponent(key)}/comments`, {
    method: 'POST',
    body,
  });
}

/**
 * The page of comments older than `before` (a comment id), oldest first, for "Show earlier comments" (`GET
 * /tasks/{key}/comments`, M4-0S). Staff only.
 */
export async function listEarlierTaskComments(
  key: string,
  before: string,
): Promise<TaskCommentDto[]> {
  const page = await api<TaskCommentList>(
    `/api/v1/tasks/${encodeURIComponent(key)}/comments${queryString({ before, limit: THREAD_PAGE_SIZE })}`,
  );
  return page.items;
}
