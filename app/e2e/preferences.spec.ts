import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { apiAcceptInvite, apiCreateUser, apiSignIn } from './support/api';
import { baseUrl, seedPassword, uniqueSuffix } from './support/config';
import { signIn } from './support/ui';

// The language and the theme persist: the language is saved on the profile and on the device, the theme on the device
// (docs/milestones/M1-identity.md, App). The test uses an account of its own, so the seeded accounts keep Spanish.

test('the language and the theme persist across reloads, devices and sign-ins', async ({
  page,
  browser,
  request,
  cspWatch,
}) => {
  const suffix = uniqueSuffix();
  const email = `prefs.${suffix}@taskel.test`;
  const name = `Preferencias ${suffix}`;
  const password = `prefs-${suffix}-password`;

  const adminToken = await apiSignIn(request, SEED.admin.email, seedPassword());
  const created = await apiCreateUser(request, adminToken, {
    email,
    name,
    kind: 'staff',
    role: 'member',
  });
  await apiAcceptInvite(request, created.invite_url, password);

  await signIn(page, email, password);
  await expect(page.getByRole('heading', { name: `Hola, ${name}` })).toBeVisible();

  // Language: English from the user menu.
  await page.getByRole('button', { name: 'Cuenta y preferencias', exact: true }).click();
  await page.getByRole('menuitemradio', { name: 'English', exact: true }).click();
  await expect(page.getByRole('heading', { name: `Hello, ${name}` })).toBeVisible();
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');

  // It stays after a reload on this device.
  await page.reload();
  await expect(page.getByRole('heading', { name: `Hello, ${name}` })).toBeVisible();

  // It is saved on the profile: another device shows English once the same account signs in.
  const otherDevice = await browser.newContext({ baseURL: baseUrl() });
  await cspWatch.watch(otherDevice);
  try {
    const other = await otherDevice.newPage();
    await signIn(other, email, password);
    await expect(other.getByRole('heading', { name: `Hello, ${name}` })).toBeVisible();
  } finally {
    await otherDevice.close();
  }

  // Theme: dark from the user menu, kept after a reload.
  await page.getByRole('button', { name: 'Account and preferences', exact: true }).click();
  await page.getByRole('menuitemradio', { name: 'Dark', exact: true }).click();
  await expect(page.locator('html')).toHaveClass(/\bdark\b/);
  await page.reload();
  await expect(page.locator('html')).toHaveClass(/\bdark\b/);
  await expect.poll(() => page.evaluate(() => window.localStorage.getItem('theme'))).toBe('dark');

  // And back to light, which the reload keeps as well.
  await page.getByRole('button', { name: 'Account and preferences', exact: true }).click();
  await page.getByRole('menuitemradio', { name: 'Light', exact: true }).click();
  await page.reload();
  await expect(page.locator('html')).not.toHaveClass(/\bdark\b/);
});
