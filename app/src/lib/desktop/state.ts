// What the desktop app keeps on this computer: the server address and the session token, which the shell holds (the token is kept
// in the operating system's keyring, or in the shell's memory when there is no keyring). The page reads them synchronously from
// this cache, which the shell fills once at start. The web app never touches it. Every change notifies the storage subscribers,
// so the components that read the address or the token update at once (lib/storage.ts).

import { useSyncExternalStore } from 'react';
import { isDesktop } from '@/lib/platform';
import { notifyStorageChange, subscribeStorage } from '@/lib/storage';
import { clearToken, loadDesktop, setServer, setToken } from './native';

export interface DesktopSnapshot {
  /** False until the shell has answered; before that nothing is known about the server or the session. */
  ready: boolean;
  /** The server address the person gave (an origin), or null when none is set yet. */
  serverUrl: string | null;
  /** The session token of this run, or null. */
  token: string | null;
  /** False when the session would not survive a restart: this computer has no keyring service. */
  tokenPersistent: boolean;
}

const INITIAL: DesktopSnapshot = {
  ready: false,
  serverUrl: null,
  token: null,
  tokenPersistent: true,
};

// Replaced, never changed in place: a new object tells `useSyncExternalStore` that something moved.
let snapshot: DesktopSnapshot = INITIAL;

/** The current state. The same object is returned until something changes. */
export function desktopSnapshot(): DesktopSnapshot {
  return snapshot;
}

export function desktopReady(): boolean {
  return snapshot.ready;
}

export function desktopServerUrl(): string | null {
  return snapshot.serverUrl;
}

export function desktopToken(): string | null {
  return snapshot.token;
}

function update(next: Partial<DesktopSnapshot>): void {
  snapshot = { ...snapshot, ...next };
  notifyStorageChange();
}

/**
 * Reads the shell's state, once. A shell that does not answer is logged, and the app then has no server and no session, so the
 * sign-in page asks for the address. Does nothing in the web app.
 */
export async function loadDesktopState(): Promise<void> {
  if (!isDesktop() || snapshot.ready) {
    return;
  }
  try {
    const loaded = await loadDesktop();
    update({
      ready: true,
      serverUrl: loaded.serverUrl,
      token: loaded.token,
      tokenPersistent: loaded.tokenPersistent,
    });
  } catch (error) {
    console.error('the desktop shell did not answer', error);
    update({ ready: true });
  }
}

/**
 * Keeps the server address. A change from one address to another forgets the session token first (the token belonged to the
 * other server); the first address leaves it alone. The cache follows only when the shell has kept the address, so a refused
 * address changes nothing. Rejects with the shell's error when it refuses the address.
 */
export async function rememberServer(origin: string): Promise<void> {
  const changed = snapshot.serverUrl !== null && snapshot.serverUrl !== origin;
  const kept = await setServer(origin);
  update(changed ? { serverUrl: kept, token: null, tokenPersistent: true } : { serverUrl: kept });
}

/** Keeps the session token, or forgets it with null. The shell says whether the keyring kept it (`tokenPersistent`). */
export function rememberToken(token: string | null): Promise<void> {
  if (token === null) {
    update({ token: null });
    return clearToken().catch((error: unknown) => {
      console.error('the desktop shell could not forget the session token', error);
    });
  }
  update({ token });
  return setToken(token)
    .then((persistent) => update({ tokenPersistent: persistent }))
    .catch((error: unknown) => {
      console.error('the desktop shell could not keep the session token', error);
    });
}

/** The desktop state for a component. Before the shell answers, `ready` is false and the rest is empty. */
export function useDesktopSnapshot(): DesktopSnapshot {
  return useSyncExternalStore(subscribeStorage, desktopSnapshot, () => INITIAL);
}
