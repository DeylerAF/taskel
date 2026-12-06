import type { APIRequestContext, Locator, Page } from '@playwright/test';
import { expect } from '@playwright/test';
import type {
  CreateTask,
  CreateTimeEntry,
  TaskDto,
  TimeEntryDto,
  TimeEntryList,
} from '../../src/types/api';
import { bearer } from './api';

// Helpers of the flows of milestone M2 (docs/milestones/M2-work-and-mcp.md, Tests): the board, the task picker, the timer
// and the API calls that set up data a flow does not create itself. The screens are driven through their labels; the API
// only creates fixtures or reads back what a flow changed.

/** A column of the board, by its status (the `data-status` of the column). */
export function column(page: Page, status: string): Locator {
  return page.locator(`section[data-status="${status}"]`);
}

/** A card of a board or a list, by its key such as `WEB-3`: the button whose name starts with the key. */
export function card(scope: Page | Locator, key: string): Locator {
  return scope.getByRole('button', { name: new RegExp(`^${key}\\b`) });
}

/** A project key of six random uppercase letters (the server's rule is 2 to 10 characters, a letter first). */
export function randomProjectKey(): string {
  return Array.from({ length: 6 }, () =>
    String.fromCharCode(65 + Math.floor(Math.random() * 26)),
  ).join('');
}

/**
 * Drags a card with the mouse into the column of `status`, the way a person does it with a pointer. The board starts a drag
 * after 6 px of movement, so the pointer moves a little before it travels to the column.
 */
export async function dragCardTo(page: Page, key: string, status: string): Promise<void> {
  const source = card(page, key);
  const target = column(page, status);
  await source.scrollIntoViewIfNeeded();
  await target.scrollIntoViewIfNeeded();
  const from = await source.boundingBox();
  const to = await target.boundingBox();
  if (!from || !to) {
    throw new Error(`the card ${key} or the column ${status} is not on screen`);
  }
  const startX = from.x + from.width / 2;
  const startY = from.y + from.height / 2;
  await page.mouse.move(startX, startY);
  await page.mouse.down();
  await page.mouse.move(startX + 12, startY + 2, { steps: 3 });
  // Into the column, below its header: the card then overlaps that column.
  await page.mouse.move(to.x + to.width / 2, to.y + Math.min(160, to.height / 2), { steps: 20 });
  await page.mouse.up();
}

/**
 * Types `search` into the task picker inside `scope` (the timer dialog or the entry dialog) and picks the row of the task
 * `key`. The picker lists a row only once its search has answered, so the click waits for the row.
 */
export async function pickTask(scope: Page | Locator, search: string, key: string): Promise<void> {
  await scope.getByLabel('Buscar tarea', { exact: true }).fill(search);
  await scope
    .getByRole('list', { name: 'Tareas', exact: true })
    .getByRole('button', { name: new RegExp(`^${key}\\b`) })
    .click();
}

/** Stops the caller's running timer, when one runs: a timer left running by an earlier run would refuse the next start. */
export async function stopRunningTimer(request: APIRequestContext, token: string): Promise<void> {
  const current = await request.get('/api/v1/timer', { headers: bearer(token) });
  expect(current.status(), 'read the timer').toBe(200);
  if ((await current.json()) !== null) {
    const stopped = await request.post('/api/v1/timer/stop', { data: {}, headers: bearer(token) });
    expect(stopped.status(), 'stop the running timer').toBe(200);
  }
}

/** Creates a task through the API (`POST /api/v1/tasks`, 201) and returns it. */
export async function apiCreateTask(
  request: APIRequestContext,
  token: string,
  body: CreateTask,
): Promise<TaskDto> {
  const response = await request.post('/api/v1/tasks', { data: body, headers: bearer(token) });
  expect(response.status(), `create the task ${body.title}`).toBe(201);
  return (await response.json()) as TaskDto;
}

/** Writes a time entry through the API (`POST /api/v1/time-entries`, 201) and returns it. */
export async function apiLogTime(
  request: APIRequestContext,
  token: string,
  body: CreateTimeEntry,
): Promise<TimeEntryDto> {
  const response = await request.post('/api/v1/time-entries', {
    data: body,
    headers: bearer(token),
  });
  expect(response.status(), `log time on ${body.task}`).toBe(201);
  return (await response.json()) as TimeEntryDto;
}

/** The entries of one person on one task, as the API lists them (`user_id` takes an id, `me` or `all`). */
export async function apiTimeEntriesOf(
  request: APIRequestContext,
  token: string,
  userId: string,
  task: string,
): Promise<TimeEntryList> {
  const query = new URLSearchParams({ user_id: userId, task, limit: '50' });
  const response = await request.get(`/api/v1/time-entries?${query.toString()}`, {
    headers: bearer(token),
  });
  expect(response.status(), `list the entries of ${task}`).toBe(200);
  return (await response.json()) as TimeEntryList;
}
