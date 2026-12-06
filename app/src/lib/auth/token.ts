import { desktopToken, rememberToken } from '@/lib/desktop/state';
import { isDesktop } from '@/lib/platform';
import { readStorage, writeStorage } from '@/lib/storage';

/**
 * The bearer token. In the web app it lives in localStorage (docs/SPEC.md section 4). In the desktop app it is kept by the shell,
 * in the operating system's keyring, and read from the page's cache of it: the desktop build never writes it to web storage
 * (docs/milestones/M7-closing.md, Desktop). It is written at sign-in and cleared at sign-out, or when the server refuses it
 * (`api()`).
 */
export const TOKEN_STORAGE_KEY = 'qd.token';

export function getStoredToken(): string | null {
  if (isDesktop()) {
    return desktopToken();
  }
  const token = readStorage(TOKEN_STORAGE_KEY);
  return token ? token : null;
}

export function storeToken(token: string | null): void {
  if (isDesktop()) {
    void rememberToken(token);
    return;
  }
  writeStorage(TOKEN_STORAGE_KEY, token);
}
