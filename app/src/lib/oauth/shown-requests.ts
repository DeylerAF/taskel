import { requestIdOf } from './consent.ts';

// The consent requests this browser has shown (milestone M7-0A, item 8; docs/milestones/M7-closing.md, Decisions). The server
// answers `not_found` both for a request that a newer connection of the same browser replaced and for one that never existed, so
// the consent page keeps a list of its own: the ids it showed in this browser, newest first. It is a per-viewer hint in the
// browser's storage under `SHOWN_REQUESTS_KEY`. Nothing sends it, and the server never reads it.

/** The key of the list in the browser's storage. */
export const SHOWN_REQUESTS_KEY = 'qd.consentRequests';

/** How many shown requests the list keeps. A browser shows a few connections a day, so an older one is long gone. */
export const MAX_SHOWN_REQUESTS = 20;

/** The shown request ids of a stored list, newest first. A value that is not such a list gives an empty one. */
export function shownRequestsOf(stored: string | null): string[] {
  if (stored === null) {
    return [];
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(stored);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) {
    return [];
  }
  const ids: string[] = [];
  for (const item of parsed) {
    if (typeof item === 'string' && requestIdOf(item) !== null && !ids.includes(item)) {
      ids.push(item);
    }
  }
  return ids.slice(0, MAX_SHOWN_REQUESTS);
}

/** The list with `requestId` first: it is the request this browser showed last. */
export function withShownRequest(shown: readonly string[], requestId: string): string[] {
  return [requestId, ...shown.filter((id) => id !== requestId)].slice(0, MAX_SHOWN_REQUESTS);
}

/**
 * Whether a request shown later in this browser replaced `requestId`. Once the browser's binding belongs to a newer request, the
 * server refuses the older one, so a request that is in the list with a newer one before it was replaced. A request this browser
 * never showed is not claimed to be replaced: its page says only that the request is gone.
 */
export function isReplacedRequest(shown: readonly string[], requestId: string): boolean {
  return shown.indexOf(requestId) > 0;
}
