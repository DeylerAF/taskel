import type { Page } from '@playwright/test';
import { SEED } from './support/accounts';
import { apiSignIn } from './support/api';
import { apiAssistantOff, apiSaveAssistant, apiStandInConnection } from './support/assistant';
import { seedPassword, uniqueSuffix } from './support/config';
import { expect, test } from './support/test';
import { capture, signIn } from './support/ui';

// The AI models page of the administration on a phone (docs/milestones/M5-oauth.md, carried over from M6, item 15). At a width of
// 390 pixels the page keeps its controls on the screen: nothing is wider than the screen, and the page does not scroll sideways.

const PHONE = { width: 390, height: 844 };

/** The elements that stick out past the right edge of the screen, named, so that a failure says which ones. */
async function elementsPastTheScreen(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const width = document.documentElement.clientWidth;
    return Array.from(document.body.querySelectorAll('*'))
      .filter((element) => {
        const box = element.getBoundingClientRect();
        return box.width > 0 && box.right > width + 1;
      })
      .slice(0, 12)
      .map((element) => {
        const text = (element.textContent ?? '').trim().replace(/\s+/g, ' ').slice(0, 40);
        const right = Math.round(element.getBoundingClientRect().right);
        return `${element.tagName.toLowerCase()} "${text}" ends at ${right} px`;
      });
  });
}

test('the AI models page fits a phone screen: nothing sticks out, and the page does not scroll sideways', async ({
  page,
  request,
}) => {
  const suffix = uniqueSuffix();
  const admin = await apiSignIn(request, SEED.admin.email, seedPassword());
  const connection = await apiStandInConnection(
    request,
    admin,
    'meta',
    `Meta en un teléfono ${suffix}`,
    `stand-in-key-meta-${suffix}`,
  );
  await apiSaveAssistant(request, admin, {
    connection_id: connection.id,
    model: 'muse-spark-1.3',
    effort: 'high',
    allow_training: false,
  });
  try {
    await page.setViewportSize(PHONE);
    await signIn(page, SEED.admin.email, seedPassword());
    await page.goto('/settings/administration/ai-models/');
    await expect(
      page.getByRole('button', { name: 'Guardar asistente', exact: true }),
    ).toBeVisible();
    await expect(page.getByRole('combobox', { name: 'Conexión', exact: true })).toBeVisible();

    expect(await elementsPastTheScreen(page), 'elements past the screen').toEqual([]);
    const width = await page.evaluate(() => document.documentElement.clientWidth);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
      width,
    );
    await capture(page, '65-admin-ai-models-phone');
  } finally {
    await apiAssistantOff(request, admin);
  }
});
