import fs from 'node:fs';
import path from 'node:path';
import { type Page, type Response, expect } from '@playwright/test';
import { SCREENS_DIR } from './config';

// Helpers of the screens. The labels are the Spanish texts of app/src/messages/es.json, which is the default language;
// every test runs in a new browser context, so the language starts as Spanish.

/** Fills the sign-in form on the current page and submits it. Returns the answer of the sign-in call. */
export async function submitSignIn(page: Page, email: string, password: string): Promise<Response> {
  await page.locator('#login-email').fill(email);
  await page.locator('#login-password').fill(password);
  const answer = page.waitForResponse(
    (response) =>
      response.request().method() === 'POST' &&
      new URL(response.url()).pathname === '/api/v1/auth/login',
  );
  await page.getByRole('button', { name: 'Entrar', exact: true }).click();
  return answer;
}

/** Opens the sign-in page and signs in with the form. The caller starts from a browser context without a session. */
export async function signIn(page: Page, email: string, password: string): Promise<void> {
  await page.goto('/login/');
  await expect(page.getByText('Iniciar sesión', { exact: true })).toBeVisible();
  const answer = await submitSignIn(page, email, password);
  expect(answer.status(), `sign in as ${email}`).toBe(200);
}

/** Signs out through the user menu of the top bar and waits for the sign-in page. */
export async function signOut(page: Page): Promise<void> {
  await page.getByRole('button', { name: 'Cuenta y preferencias' }).click();
  await page.getByRole('menuitem', { name: 'Cerrar sesión', exact: true }).click();
  await expect(page).toHaveURL(/\/login\/$/);
}

/** Saves a full-page screenshot of the current screen as `target/e2e/screens/<name>.png`. */
export async function capture(page: Page, name: string): Promise<void> {
  fs.mkdirSync(SCREENS_DIR, { recursive: true });
  await page.screenshot({
    path: path.join(SCREENS_DIR, `${name}.png`),
    fullPage: true,
    animations: 'disabled',
  });
}

/** The navigation of the signed-in shell that is visible at the current width. */
export function mainNavigation(page: Page) {
  return page.getByRole('navigation', { name: 'Navegación principal' });
}
