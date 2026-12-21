import type { TaskKind, TaskPriority, TaskStatus } from '@/types/api';

// The values of tasks and projects that the screens of milestone M2 share (docs/milestones/M2-work-and-mcp.md).
// The server decides what is allowed; these lists only order the choices and shape the screens.

/** Every status, in the order of the workflow: the board columns and the status select follow it. */
export const TASK_STATUSES: readonly TaskStatus[] = [
  'backlog',
  'todo',
  'in_progress',
  'in_review',
  'done',
  'canceled',
];

/** The statuses of a task that is still open: `done` and `canceled` are closed. */
export const OPEN_TASK_STATUSES: readonly TaskStatus[] = [
  'backlog',
  'todo',
  'in_progress',
  'in_review',
];

export const TASK_PRIORITIES: readonly TaskPriority[] = ['low', 'medium', 'high', 'urgent'];

export const TASK_KINDS: readonly TaskKind[] = ['task', 'bug', 'improvement'];

/** The kinds of object the activity log names, in the order its filter offers them. */
export const ACTIVITY_ENTITY_TYPES = [
  'project',
  'task',
  'time_entry',
  'user',
  'client',
  'token',
  'ticket',
  'model_connection',
  'assistant',
  'webhook',
] as const;

/** A project key as the server accepts it: 2 to 10 characters, a letter first, then letters and digits. */
const PROJECT_KEY = /^[A-Z][A-Z0-9]{1,9}$/;

/** A task key: the project key, a dash and the number of the task (`WEB-12`). */
const TASK_KEY = /^([A-Z][A-Z0-9]{1,9})-([1-9][0-9]*)$/;

/**
 * The project key of a text (a search parameter or a typed key), trimmed and uppercased, or null when it is not one.
 */
export function normalizeProjectKey(value: string | null | undefined): string | null {
  const key = (value ?? '').trim().toUpperCase();
  return PROJECT_KEY.test(key) ? key : null;
}

/** The task key of a text, such as the `task` search parameter, trimmed and uppercased, or null when it is not one. */
export function normalizeTaskKey(value: string | null | undefined): string | null {
  const key = (value ?? '').trim().toUpperCase();
  return TASK_KEY.test(key) ? key : null;
}

/** The project key of a task key (`WEB` for `WEB-12`). */
export function projectKeyOf(taskKey: string): string {
  return taskKey.slice(0, taskKey.lastIndexOf('-'));
}
