import { useSyncExternalStore } from 'react';
import { rememberServer } from '@/lib/desktop/state';
import { isDesktop } from '@/lib/platform';
import { subscribeStorage } from '@/lib/storage';
import { apiBaseUrl } from './client';

export { normalizeServerUrl } from './server-url-policy';

/**
 * Keeps the desktop app's server address. The shell checks the address rules and forgets the session token when the address
 * changes, before the new address is kept (docs/milestones/M7-closing.md, Desktop). Rejects when the shell refuses the address.
 * The web app has no server address of its own: its API is the page's origin, so nothing is kept there.
 */
export async function saveServerUrl(url: string): Promise<void> {
  if (!isDesktop()) {
    return;
  }
  await rememberServer(url);
}

/**
 * The API base URL in effect (`apiBaseUrl()`), re-read whenever the saved address changes. It is empty during
 * prerendering, hydration and the desktop start-up, so the first client render matches the prerendered HTML.
 */
export function useServerUrl(): string {
  return useSyncExternalStore(subscribeStorage, apiBaseUrl, () => '');
}
