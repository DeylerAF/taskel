/**
 * Rules of the desktop app's server address (docs/SPEC.md section 5; docs/milestones/M1-identity.md, Decisions of M1-C
 * and of the security review). Plain functions with no browser or React import, so the rules are tested without a window
 * (app/e2e/server-url.spec.ts).
 */

/** The hosts that are this computer. A plain http address is accepted for them and for no other host. */
const THIS_COMPUTER = new Set(['localhost', '127.0.0.1', '[::1]']);

/**
 * Checks an address typed by the user. An https address is accepted for any host; an http address only when its host is
 * this computer. No path, query, fragment or credentials. A session token travels with every request, so it must not
 * cross the network in clear text. Returns the origin (no trailing slash), or null when the address is not usable.
 */
export function normalizeServerUrl(input: string): string | null {
  let url: URL;
  try {
    url = new URL(input.trim());
  } catch {
    return null;
  }
  const secure = url.protocol === 'https:';
  const onThisComputer = url.protocol === 'http:' && THIS_COMPUTER.has(url.hostname);
  if (!secure && !onThisComputer) {
    return null;
  }
  if (url.pathname !== '/' || url.search !== '' || url.hash !== '') {
    return null;
  }
  if (url.username !== '' || url.password !== '') {
    return null;
  }
  return url.origin;
}

/** What the desktop app keeps for its server: the address, and the session token that the server issued. */
export interface ServerUrlStore {
  readServerUrl(): string | null;
  writeServerUrl(url: string | null): void;
  /** Forgets the stored session token on this device. The server is not told. */
  forgetToken(): void;
}

/**
 * Saves the server address, or forgets it (null) so the default applies again. A session token belongs to the server
 * that issued it, so a changed address forgets the token before the new address is kept: the next request never carries
 * the token of one server to another host.
 */
export function storeServerUrl(store: ServerUrlStore, url: string | null): void {
  if (store.readServerUrl() !== url) {
    store.forgetToken();
  }
  store.writeServerUrl(url);
}
