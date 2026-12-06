import type { ConsoleMessage, Page } from '@playwright/test';
import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { figureOf } from './support/reports';
import { expect, test } from './support/test';
import { signIn } from './support/ui';

// The browser console of the sign-in page and of the staff dashboard stays free of errors in the light and in the dark
// system scheme (docs/milestones/M4-dashboard.md, Tests; M4-C open point 1). A hydration mismatch (React error #418) showed
// only with a dark system scheme, when the theme icon of the sign-in page drew another icon on the client than on the server,
// so each scheme is checked on both pages.

/** The errors a page logs from the moment the listener is attached: console errors and uncaught exceptions. */
function watchErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on('console', (message: ConsoleMessage) => {
    if (message.type() === 'error') {
      errors.push(`console: ${message.text()}`);
    }
  });
  page.on('pageerror', (error) => {
    errors.push(`uncaught: ${error.message}`);
  });
  return errors;
}

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`in the ${scheme} scheme`, () => {
    test.use({ colorScheme: scheme });

    test('the sign-in page logs no error once it has loaded', async ({ page }) => {
      const errors = watchErrors(page);
      await page.goto('/login/');
      await expect(page.getByText('Iniciar sesión', { exact: true })).toBeVisible();
      // The theme button is enabled only after hydration, so the page is fully loaded when it is enabled.
      await expect(
        page.getByRole('button', { name: 'Cambiar entre tema claro y oscuro', exact: true }),
      ).toBeEnabled();
      if (scheme === 'dark') {
        await expect(page.locator('html')).toHaveClass(/(^|\s)dark(\s|$)/);
      } else {
        await expect(page.locator('html')).not.toHaveClass(/(^|\s)dark(\s|$)/);
      }
      expect(errors).toEqual([]);
    });

    test('the dashboard logs no error once its figures have loaded', async ({ page }) => {
      const errors = watchErrors(page);
      await signIn(page, SEED.admin.email, seedPassword());
      await expect(
        page.getByRole('heading', { name: `Hola, ${SEED.admin.name}`, exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('heading', { name: 'Indicadores', exact: true })).toBeVisible();
      await expect(figureOf(page, 'Horas por día y proyecto')).toBeVisible();
      await page.waitForLoadState('networkidle');
      expect(errors).toEqual([]);
    });
  });
}
