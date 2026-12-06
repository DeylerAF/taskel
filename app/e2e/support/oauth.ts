import { createHash, randomBytes } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { type APIRequestContext, type Page, type Route, expect } from '@playwright/test';
import { bearer } from './api';
import { baseUrl, uniqueSuffix } from './config';
import { MCP_PROTOCOL } from './mcp';

// The OAuth flow of milestone M5 as Claude's client drives it (docs/milestones/M5-oauth.md, Tests; milestone M5-D). The server of the
// suite pins the one client of scripts/fixtures/oauth-clients.json (TASKEL_OAUTH_CLIENTS_FILE), so no test fetches a document from the
// network. A browser never reaches the loopback callback of the client: `catchCallback` takes the navigation to it.
// The demonstration walk (app/e2e/demo) pins its own client, scripts/fixtures/demo-oauth-clients.json, and names it in
// TASKEL_E2E_OAUTH_CLIENTS; the suite keeps the default.

const CLIENTS_FILE =
  process.env.TASKEL_E2E_OAUTH_CLIENTS ??
  path.resolve(__dirname, '..', '..', '..', 'scripts', 'fixtures', 'oauth-clients.json');

interface PinnedClient {
  client_id: string;
  client_name: string;
  redirect_uris: string[];
}

function pinnedClient(): PinnedClient {
  const pinned = JSON.parse(fs.readFileSync(CLIENTS_FILE, 'utf8')) as Record<string, PinnedClient>;
  const entries = Object.values(pinned);
  if (entries.length !== 1) {
    throw new Error(`${CLIENTS_FILE} must pin exactly one client`);
  }
  return entries[0];
}

const CLIENT = pinnedClient();

/** The client's id, its metadata address (the server pins it and never fetches it). */
export const CLIENT_ID = CLIENT.client_id;

/** The host of the client id: the first fact the consent page shows. */
export const CLIENT_HOST = new URL(CLIENT_ID).host;

/** The name the client gives itself. The consent page and the list of applications mark it as not verified. */
export const CLIENT_NAME = CLIENT.client_name;

/** The port of the loopback callback. The client registers no port, and a loopback redirect matches with the port ignored. */
export const CALLBACK_PORT = 47124;

/** The redirect URI the client sends, which the token exchange must send again, exactly as it was sent. */
export const REDIRECT_URI = `http://localhost:${CALLBACK_PORT}/callback`;

if (!CLIENT.redirect_uris.includes('http://localhost/callback')) {
  throw new Error('the pinned client must list the loopback callback without a port');
}

/** The answer of the token endpoint that the tests read. */
export interface Issued {
  access_token: string;
  refresh_token?: string;
  token_type: string;
  expires_in: number;
  scope: string;
}

/** An authorization request that the server stored, with what the client keeps to finish it. */
export interface Started {
  requestId: string;
  consentUrl: string;
  state: string;
  verifier: string;
}

const base64url = (bytes: Buffer): string => bytes.toString('base64url');

/** A PKCE verifier: 43 random characters (RFC 7636, 4.1). */
function newVerifier(): string {
  return base64url(randomBytes(32));
}

/** The S256 challenge of a verifier (RFC 7636, 4.2). */
function challengeOf(verifier: string): string {
  return base64url(createHash('sha256').update(verifier).digest());
}

/**
 * Starts an authorization request the way Claude does, with PKCE S256, the resource of the server and `mcp offline_access`. The
 * server stores it and answers with a redirect to the consent page, which this returns without following it. Nothing is approved.
 * The request goes through the page's own request context: the binding cookie that the server sets belongs to the browser of the
 * page, and the consent page of that browser must send it back (milestone M5, review finding 2).
 */
export async function startAuthorization(
  page: Page,
  scope = 'mcp offline_access',
): Promise<Started> {
  const verifier = newVerifier();
  const state = `e2e-${uniqueSuffix()}`;
  const query = new URLSearchParams({
    response_type: 'code',
    client_id: CLIENT_ID,
    redirect_uri: REDIRECT_URI,
    code_challenge: challengeOf(verifier),
    code_challenge_method: 'S256',
    scope,
    state,
    resource: `${baseUrl()}/mcp`,
  });
  const response = await page.request.get(`/oauth/authorize?${query.toString()}`, {
    maxRedirects: 0,
  });
  expect(response.status(), 'the authorization request redirects to the consent page').toBe(302);
  const consentUrl = response.headers().location;
  const requestId = new URL(consentUrl).searchParams.get('request');
  if (!requestId) {
    throw new Error(`the redirect has no consent request: ${consentUrl}`);
  }
  return { requestId, consentUrl, state, verifier };
}

/**
 * Takes the browser's navigation to the client's loopback callback. The page gets a short text in its place, and the promise
 * resolves with the address the browser was sent to. Register it before the press that sends the browser there.
 */
export function catchCallback(page: Page): Promise<URL> {
  return new Promise<URL>((resolve, reject) => {
    const timer = setTimeout(() => {
      reject(new Error('the browser was not sent to the loopback callback'));
    }, 20_000);
    void page.route(
      (url) =>
        url.hostname === 'localhost' &&
        url.port === String(CALLBACK_PORT) &&
        url.pathname === '/callback',
      (route: Route) => {
        clearTimeout(timer);
        resolve(new URL(route.request().url()));
        return route.fulfill({
          status: 200,
          contentType: 'text/plain',
          body: 'The application received the answer.',
        });
      },
    );
  });
}

/** The token exchange of an authorization code, sent the way the client sends it (RFC 6749, 4.1.3). */
export async function exchangeCode(
  request: APIRequestContext,
  code: string,
  verifier: string,
): Promise<Issued> {
  const response = await request.post('/oauth/token', {
    form: {
      grant_type: 'authorization_code',
      code,
      redirect_uri: REDIRECT_URI,
      client_id: CLIENT_ID,
      code_verifier: verifier,
    },
  });
  expect(response.status(), 'the code is exchanged for tokens').toBe(200);
  return (await response.json()) as Issued;
}

/** The status of a call to the MCP endpoint with `token`: 200 for a token that works there, 401 for one that does not. */
export async function mcpStatus(request: APIRequestContext, token: string): Promise<number> {
  const response = await request.post(`${baseUrl()}/mcp`, {
    headers: {
      ...bearer(token),
      Accept: 'application/json, text/event-stream',
      'MCP-Protocol-Version': MCP_PROTOCOL,
    },
    data: { jsonrpc: '2.0', id: 1, method: 'tools/list', params: {} },
  });
  return response.status();
}

/** Whether the page scrolls sideways at its current width: a phone screen must show every entry without it. */
export async function scrollsSideways(page: Page): Promise<boolean> {
  return page.evaluate(
    () => document.documentElement.scrollWidth > document.documentElement.clientWidth,
  );
}
