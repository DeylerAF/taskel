import path from 'node:path';
import { defineConfig } from '@playwright/test';

// The demonstration walk (docs/demo.md, milestone M7-C). `scripts/demo.sh` (the gate part `demo`) fills a throwaway database with
// `seed --demo`, starts the server and the stand-in of the model providers, and runs this one spec in headless Chrome at 1280 by
// 800. The video is recorded by the spec itself (recorder.ts), not by Playwright's `video` option, which needs an ffmpeg build the
// gates never download. Nothing here starts a server or a window that a person sees. The default suite (`scripts/e2e.sh`) does not
// match this file: its configuration matches `*.spec.ts` only.
const root = path.resolve(__dirname, '..', '..', '..');
const outDir = path.join(root, 'target', 'demo');
const baseURL = process.env.TASKEL_E2E_BASE_URL;

if (!baseURL) {
  throw new Error(
    'TASKEL_E2E_BASE_URL is not set: run scripts/gate.sh demo, which starts the server',
  );
}

export default defineConfig({
  testDir: '.',
  testMatch: 'walk.demo.ts',
  outputDir: path.join(outDir, 'results'),
  fullyParallel: false,
  workers: 1,
  retries: 0,
  forbidOnly: true,
  // A walk of thirteen steps with a pause after each one takes minutes; encoding its video takes a few more.
  timeout: 1_500_000,
  expect: { timeout: 10_000 },
  reporter: [['list']],
  use: {
    baseURL,
    // A step that cannot find its control fails within these limits, not at the end of the test's timeout.
    actionTimeout: 20_000,
    navigationTimeout: 30_000,
    // The installed Google Chrome (/opt/google/chrome), headless only: no browser download, no window.
    channel: 'chrome',
    headless: true,
    viewport: { width: 1280, height: 800 },
    trace: 'off',
    screenshot: 'off',
  },
});
