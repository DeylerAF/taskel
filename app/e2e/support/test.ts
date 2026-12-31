import { expect, test as base } from '@playwright/test';
import { SEED } from './accounts';
import { apiSignIn, bearer } from './api';
import { seedPassword } from './config';
import { CspWatch } from './csp';
import { staffReplies } from './tickets';

export { expect } from '@playwright/test';

// The test function of the suite. Every test watches its browser for Content-Security-Policy violations
// (docs/milestones/M2-work-and-mcp.md, "Carried over from M1"): a test that the policy breaks fails, even when its own
// assertions pass. A test that expects a violation calls `cspWatch.reset()` after it has seen the violation. A browser
// context that the test opens itself (a second device, an invitation in a fresh context) is watched with
// `await cspWatch.watch(context)`: the automatic fixture watches only the context of the test's own page.
export const test = base.extend<{ cspWatch: CspWatch; seedUnread: void }>({
  // The filter tests of the portal's list open TK-1001, which marks it read. The seed leaves it unread and later tests
  // rely on that, so after such a test a staff reply makes it unread again (a public reply changes no status).
  seedUnread: [
    async ({ request }, use, testInfo) => {
      await use();
      if (!testInfo.file.endsWith('portal-ticket-filters.spec.ts')) return;
      const acme = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
      const response = await request.get('/api/v1/tickets/TK-1001', { headers: bearer(acme) });
      const ticket = (await response.json()) as { unread?: boolean };
      if (ticket.unread === false) await staffReplies(request, 'TK-1001', 1, 'unread again');
    },
    { auto: true },
  ],
  cspWatch: [
    async ({ context }, use) => {
      const watch = new CspWatch();
      await watch.watch(context);
      await use(watch);
      expect(
        watch.violations(),
        'Content-Security-Policy violations reported by the browser',
      ).toEqual([]);
    },
    { auto: true },
  ],
});
