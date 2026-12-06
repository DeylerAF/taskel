import { randomUUID } from 'node:crypto';
import path from 'node:path';

// Settings of the end-to-end suite. `scripts/e2e.sh` sets them: the server it started and the password of the
// development accounts from `.env`. Nothing here is a default for a real deployment.

/** Folder of the screenshots of the main screens (docs/milestones/M1-identity.md, Tests). Recreated on every run. */
export const SCREENS_DIR = path.resolve(__dirname, '..', '..', '..', 'target', 'e2e', 'screens');

/** Address of the server under test, for example `http://127.0.0.1:52013`. */
export function baseUrl(): string {
  const value = process.env.TASKEL_E2E_BASE_URL;
  if (!value) {
    throw new Error(
      'TASKEL_E2E_BASE_URL is not set: run scripts/gate.sh e2e, which starts the server',
    );
  }
  return value;
}

/**
 * Address of the stand-in of the model providers, for example `http://127.0.0.1:52014` (`TASKEL_E2E_STANDIN_URL`). `scripts/e2e.sh`
 * starts it; a model connection of the suite points at it, and no suite calls a real provider.
 */
export function standInUrl(): string {
  const value = process.env.TASKEL_E2E_STANDIN_URL;
  if (!value) {
    throw new Error(
      'TASKEL_E2E_STANDIN_URL is not set: run scripts/gate.sh e2e, which starts the stand-in',
    );
  }
  return value;
}

/**
 * The model of each Messages request that the stand-in received, oldest first (`GET /__requests` of the stand-in). Its answers do not
 * name the model, so a test that shows which model a conversation asked for reads the requests here (milestone M7 review).
 */
export async function standInRequestedModels(): Promise<string[]> {
  const response = await fetch(new URL('/__requests', standInUrl()));
  if (!response.ok) {
    throw new Error(`the stand-in did not list its requests: HTTP ${response.status}`);
  }
  const models: unknown = await response.json();
  if (!isStringList(models)) {
    throw new Error('the stand-in listed something other than model names');
  }
  return models;
}

function isStringList(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === 'string');
}

/** The password of the development accounts (`TASKEL_SEED_PASSWORD`), used exactly as the seed command used it. */
export function seedPassword(): string {
  const value = process.env.TASKEL_SEED_PASSWORD;
  if (!value) {
    throw new Error('TASKEL_SEED_PASSWORD is not set: scripts/e2e.sh reads it from .env');
  }
  return value;
}

/** A short unique text, so that data created by one test never clashes with another test or an earlier run. */
export function uniqueSuffix(): string {
  return randomUUID().slice(0, 8);
}
