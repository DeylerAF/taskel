import { ApiError } from './client';

/**
 * Query string of a list request. A filter that is `undefined` is left out of the address, so the server applies
 * no filter for it. Every value is sent as text. A list repeats its name (`status=todo&status=done`), which is how
 * the server reads a filter that takes several values.
 */
export function queryString(
  params: Record<string, string | number | boolean | string[] | undefined>,
): string {
  const search = new URLSearchParams();
  for (const [name, value] of Object.entries(params)) {
    if (Array.isArray(value)) {
      for (const item of value) {
        search.append(name, item);
      }
    } else if (value !== undefined) {
      search.set(name, String(value));
    }
  }
  const text = search.toString();
  return text === '' ? '' : `?${text}`;
}

/**
 * How many older items a thread page asks for: the messages of a ticket (`GET /tickets/{key}/messages`) and the comments of
 * a task (`GET /tasks/{key}/comments`). The server takes 1 to 50 and answers 50 when no limit is given.
 */
export const THREAD_PAGE_SIZE = 50;

/**
 * Retry rule of the list and detail queries: only an unreachable server is asked again, twice. An answer from the
 * server (`not_found`, `forbidden` and so on) is final, so the page shows it at once.
 */
export function retryWhenUnreachable(failureCount: number, error: Error): boolean {
  return error instanceof ApiError && error.status === 0 && failureCount < 2;
}
