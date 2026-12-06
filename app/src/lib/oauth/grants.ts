import type { MessageKey } from '@/lib/i18n/i18n-provider';

/**
 * The most connected applications one person may hold at a time (docs/milestones/M5-oauth.md, Rules: 20 live grants per person).
 * The server enforces it; the pages only say it.
 */
export const MAX_CONNECTED_APPLICATIONS = 20;

/**
 * The plain sentences of what a grant allows, in the order the pages show them: `mcp` is the access to the tools, and
 * `offline_access` keeps the connection after the first hour. A scope without a sentence adds nothing to the page.
 */
export function accessSentenceKeys(scopes: readonly string[]): MessageKey[] {
  const keys: MessageKey[] = [];
  if (scopes.includes('mcp')) {
    keys.push('oauth.scope.mcp');
  }
  if (scopes.includes('offline_access')) {
    keys.push('oauth.scope.offline');
  }
  return keys;
}
