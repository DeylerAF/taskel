import type { BrowserContext, Page } from '@playwright/test';

// What a browser reports when a Content-Security-Policy blocks something. Chrome writes "Refused to execute inline script
// because it violates the following Content Security Policy directive…" to the console, and the page fires a
// `securitypolicyviolation` event. Both are recorded, so that a missing console message cannot hide a violation.

const CONSOLE_PATTERN = /Content Security Policy|violates the following/i;
const REPORT = '__qdCspReport';

/** The violations that the pages of one browser context reported. */
export class CspWatch {
  private found: string[] = [];

  /** Starts watching every page of `context`: the pages it has now and the ones it opens later. */
  async watch(context: BrowserContext): Promise<void> {
    // Context-level bindings and scripts reach pages that already exist and pages opened later, in every frame.
    await context.exposeFunction(REPORT, (text: string) => {
      this.found.push(`event: ${text}`);
    });
    await context.addInitScript((binding: string) => {
      document.addEventListener('securitypolicyviolation', (event) => {
        const report = (
          window as unknown as Record<string, ((text: string) => unknown) | undefined>
        )[binding];
        report?.(`${event.violatedDirective} blocked ${event.blockedURI || 'inline code'}`);
      });
    }, REPORT);
    for (const page of context.pages()) {
      this.listen(page);
    }
    context.on('page', (page) => this.listen(page));
  }

  private listen(page: Page): void {
    page.on('console', (message) => {
      if (CONSOLE_PATTERN.test(message.text())) {
        this.found.push(`console ${message.type()}: ${message.text()}`);
      }
    });
  }

  /** Every violation reported so far. */
  violations(): string[] {
    return [...this.found];
  }

  /** Forgets the violations reported so far. Only a test that expects a violation calls it. */
  reset(): void {
    this.found = [];
  }
}
