import { expect, test as base } from '@playwright/test';
import { CspWatch } from './csp';

export { expect } from '@playwright/test';

// The test function of the suite. Every test watches its browser for Content-Security-Policy violations
// (docs/milestones/M2-work-and-mcp.md, "Carried over from M1"): a test that the policy breaks fails, even when its own
// assertions pass. A test that expects a violation calls `cspWatch.reset()` after it has seen the violation. A browser
// context that the test opens itself (a second device, an invitation in a fresh context) is watched with
// `await cspWatch.watch(context)`: the automatic fixture watches only the context of the test's own page.
export const test = base.extend<{ cspWatch: CspWatch }>({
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
