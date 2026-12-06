import type { Page } from '@playwright/test';
import { SEED } from './support/accounts';
import { seedPassword } from './support/config';
import { expect, test } from './support/test';
import { capture, mainNavigation, signIn } from './support/ui';

// The top navigation of the signed-in shell at a phone width (docs/milestones/M6-assistant.md, item 11). The staff home and the
// portal, which clients open on a phone, show every entry whole: none is cut at an edge, and the page does not scroll sideways.

const PHONE = { width: 390, height: 844 };

/** Every entry of the main navigation is on the screen, whole, and nothing scrolls sideways. */
async function expectNavigationFitsPhone(page: Page): Promise<void> {
  const nav = mainNavigation(page);
  await expect(nav).toBeVisible();
  const links = nav.getByRole('link');
  const count = await links.count();
  expect(count).toBeGreaterThan(2);
  const width = await page.evaluate(() => document.documentElement.clientWidth);
  for (let index = 0; index < count; index += 1) {
    const link = links.nth(index);
    await expect(link).toBeVisible();
    const box = await link.boundingBox();
    if (!box) {
      throw new Error(`entry ${index} of the navigation is not on the screen`);
    }
    expect(box.x, `entry ${index} starts inside the screen`).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width, `entry ${index} ends inside the screen`).toBeLessThanOrEqual(width);
  }
  // The row does not scroll inside itself either: its content is no wider than its box.
  const overflow = await nav.evaluate((element) => element.scrollWidth - element.clientWidth);
  expect(overflow, 'the navigation scrolls inside itself').toBeLessThanOrEqual(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
    width,
  );
}

test('the staff navigation fits a phone screen', async ({ page }) => {
  await page.setViewportSize(PHONE);
  await signIn(page, SEED.admin.email, seedPassword());
  await expect(
    page.getByRole('heading', { name: `Hola, ${SEED.admin.name}`, exact: true }),
  ).toBeVisible();
  await expectNavigationFitsPhone(page);
  await capture(page, '45-narrow-staff-shell');
});

test('the portal navigation of a client administrator fits a phone screen', async ({ page }) => {
  await page.setViewportSize(PHONE);
  await signIn(page, SEED.acmeAdmin.email, seedPassword());
  await expect(page.getByRole('heading', { name: `Hola, ${SEED.acmeAdmin.name}` })).toBeVisible();
  await expectNavigationFitsPhone(page);
  await capture(page, '46-narrow-portal-shell');
});
