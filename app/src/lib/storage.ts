// Browser storage for per-viewer state (locale, token, saved server address). Storage can be missing
// or throw (private windows, blocked site data), so every access is guarded and the page keeps
// working without it.

const CHANGE_EVENT = 'qd:storage-change';

export function readStorage(key: string): string | null {
  if (typeof window === 'undefined') {
    return null;
  }
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function writeStorage(key: string, value: string | null): void {
  if (typeof window === 'undefined') {
    return;
  }
  try {
    if (value === null) {
      window.localStorage.removeItem(key);
    } else {
      window.localStorage.setItem(key, value);
    }
  } catch {
    // Storage is unavailable: the value only lasts for this page view.
  }
  window.dispatchEvent(new Event(CHANGE_EVENT));
}

/**
 * Tells the subscribers that a value changed although it is not in the browser's storage: the desktop app keeps its server
 * address and session token in the shell (lib/desktop/state.ts).
 */
export function notifyStorageChange(): void {
  if (typeof window === 'undefined') {
    return;
  }
  window.dispatchEvent(new Event(CHANGE_EVENT));
}

/** Calls `onChange` whenever a stored value changes, in this tab or in another one. */
export function subscribeStorage(onChange: () => void): () => void {
  window.addEventListener('storage', onChange);
  window.addEventListener(CHANGE_EVENT, onChange);
  return () => {
    window.removeEventListener('storage', onChange);
    window.removeEventListener(CHANGE_EVENT, onChange);
  };
}
