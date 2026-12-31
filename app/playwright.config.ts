import path from 'node:path';
import { defineConfig } from '@playwright/test';

// The end-to-end suite of milestone M1 (docs/milestones/M1-identity.md, Tests). `scripts/e2e.sh` (the gate part `e2e`)
// builds the export, starts the server on a spare loopback port against a throwaway database, seeds it and sets
// TASKEL_E2E_BASE_URL to that server. Nothing here starts a server or a browser window: Chrome runs headless.
const root = path.resolve(__dirname, '..');
const outDir = path.join(root, 'target', 'e2e');
const baseURL = process.env.TASKEL_E2E_BASE_URL;

if (!baseURL) {
  throw new Error(
    'TASKEL_E2E_BASE_URL is not set: run scripts/gate.sh e2e, which starts the server it needs',
  );
}

const LAST = '**/portal-tab-title.spec.ts';

export default defineConfig({
  testDir: './e2e',
  testMatch: '**/*.spec.ts',
  outputDir: path.join(outDir, 'results'),
  // The tests share one database. They run one after another, so no two of them write at the same time.
  fullyParallel: false,
  workers: 1,
  retries: 0,
  forbidOnly: true,
  timeout: 90_000,
  expect: { timeout: 10_000 },
  reporter: [['list']],
  use: {
    baseURL,
    // The installed Google Chrome (/opt/google/chrome), headless only: no browser download, no window.
    channel: 'chrome',
    headless: true,
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    video: 'off',
  },
  // The tab-title tests (TK-1031) open Acme's tickets as the client, which marks them read. portal.spec.ts counts on the
  // unread marks of the seed, so those tests run in a project of their own, after every other file.
  projects: [
    { name: 'main', testIgnore: LAST },
    { name: 'last', testMatch: LAST, dependencies: ['main'] },
  ],
});
