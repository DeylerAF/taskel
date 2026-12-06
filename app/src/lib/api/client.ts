import { getStoredToken, storeToken } from '@/lib/auth/token';
import { desktopServerUrl } from '@/lib/desktop/state';
import { isDesktop } from '@/lib/platform';

/**
 * Every failed request: an answer with a non-2xx status, or `status 0` when the server cannot be
 * reached. `body` keeps the parsed JSON of the answer, when there was one. `retryAfter` is the
 * `Retry-After` value of a rate-limited answer, when the browser lets the page read that header.
 */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly fields: Record<string, string>;
  readonly body: unknown;
  readonly retryAfter: number | null;

  constructor(
    status: number,
    code: string,
    message: string,
    fields: Record<string, string> = {},
    body?: unknown,
    retryAfter: number | null = null,
  ) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.fields = fields;
    this.body = body;
    this.retryAfter = retryAfter;
  }
}

export interface ApiRequestInit extends Omit<RequestInit, 'body'> {
  /** Objects and arrays are sent as JSON; strings, FormData and Blobs are sent unchanged. */
  body?: unknown;
  /**
   * The public endpoints (sign-in, invitations) send no bearer token, and a 401 answer to them does
   * not end the stored session.
   */
  anonymous?: boolean;
}

interface ErrorEnvelope {
  code: string;
  message: string;
  fields: Record<string, string>;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function stripTrailingSlashes(url: string): string {
  return url.replace(/\/+$/, '');
}

/**
 * Base URL of the API (docs/SPEC.md section 4). In the desktop app: the server address the person gave, which the shell keeps;
 * without one, `NEXT_PUBLIC_API_URL` (set only in development and smoke builds), and otherwise empty, because the desktop app
 * asks for its server before it calls anything (docs/milestones/M7-closing.md, Desktop). In the web app:
 * `NEXT_PUBLIC_API_URL`, then the page origin. Empty while the page is prerendered. The production export never has
 * `NEXT_PUBLIC_API_URL` (app/.env.development is read by `next dev` only).
 */
export function apiBaseUrl(): string {
  if (isDesktop()) {
    const saved = desktopServerUrl();
    if (saved) {
      return stripTrailingSlashes(saved);
    }
    const configured = process.env.NEXT_PUBLIC_API_URL;
    return configured ? stripTrailingSlashes(configured) : '';
  }
  const configured = process.env.NEXT_PUBLIC_API_URL;
  if (configured) {
    return stripTrailingSlashes(configured);
  }
  if (typeof window === 'undefined') {
    return '';
  }
  return window.location.origin;
}

function parseJson(text: string): unknown {
  if (text === '') {
    return undefined;
  }
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return undefined;
  }
}

/** Reads `{"error":{"code","message","fields"}}` (docs/SPEC.md section 3). */
function readErrorEnvelope(body: unknown): ErrorEnvelope | undefined {
  if (!isRecord(body) || !isRecord(body.error)) {
    return undefined;
  }
  const { code, message, fields } = body.error;
  if (typeof code !== 'string' || typeof message !== 'string') {
    return undefined;
  }
  const messages: Record<string, string> = {};
  if (isRecord(fields)) {
    for (const [name, text] of Object.entries(fields)) {
      if (typeof text === 'string') {
        messages[name] = text;
      }
    }
  }
  return { code, message, fields: messages };
}

/** `Retry-After` in seconds. Other origins cannot read it unless the server exposes it (CORS). */
function retryAfterSeconds(response: Response): number | null {
  const value = response.headers.get('Retry-After')?.trim() ?? '';
  return /^\d+$/.test(value) ? Number(value) : null;
}

/**
 * Sends one request and returns its successful answer. A failed answer throws an `ApiError` with the code of
 * the server's error envelope; an unreachable server throws one with `status 0`. Adds the bearer token when one
 * is stored (never for `anonymous` calls), and sends objects as JSON. A 401 answer to a call with the stored
 * token forgets that token: the route guards then send the person to the sign-in page.
 */
async function send(path: string, init: ApiRequestInit): Promise<Response> {
  const { body, headers: givenHeaders, anonymous = false, ...rest } = init;
  const headers = new Headers(givenHeaders);
  if (!headers.has('Accept')) {
    headers.set('Accept', 'application/json');
  }

  let payload: BodyInit | undefined;
  if (typeof body === 'string' || body instanceof FormData || body instanceof Blob) {
    payload = body;
  } else if (body !== undefined && body !== null) {
    payload = JSON.stringify(body);
    if (!headers.has('Content-Type')) {
      headers.set('Content-Type', 'application/json');
    }
  }

  const token = anonymous ? null : getStoredToken();
  if (token && !headers.has('Authorization')) {
    headers.set('Authorization', `Bearer ${token}`);
  }

  const base = apiBaseUrl();
  if (base === '' && isDesktop()) {
    // The desktop app has no server until the person gives one: nothing is sent to a relative address.
    throw new ApiError(0, 'unreachable', 'The server could not be reached.');
  }

  let response: Response;
  try {
    response = await fetch(`${base}${path}`, { ...rest, headers, body: payload });
  } catch {
    throw new ApiError(0, 'unreachable', 'The server could not be reached.');
  }

  if (!response.ok) {
    const parsed = parseJson(await response.text());
    if (response.status === 401 && token !== null && getStoredToken() === token) {
      // The server ended this session: signed out elsewhere, revoked, expired or deactivated.
      storeToken(null);
    }
    const envelope = readErrorEnvelope(parsed);
    throw new ApiError(
      response.status,
      envelope?.code ?? 'http_error',
      envelope?.message ?? (response.statusText || `HTTP ${response.status}`),
      envelope?.fields,
      parsed,
      retryAfterSeconds(response),
    );
  }
  return response;
}

/**
 * Calls the API. `path` is relative to `apiBaseUrl()`, for example `/api/v1/meta` or `/healthz`.
 * Adds the bearer token when one is stored (never for `anonymous` calls) and sends objects as JSON.
 * A 401 answer to a call with the stored token forgets that token: the route guards then send the
 * person to the sign-in page.
 */
export async function api<T>(path: string, init: ApiRequestInit = {}): Promise<T> {
  const response = await send(path, init);
  const text = await response.text();
  if (text === '') {
    return undefined as T;
  }
  const parsed = parseJson(text);
  if (parsed === undefined) {
    throw new ApiError(
      response.status,
      'invalid_response',
      'The server sent a body that is not JSON.',
    );
  }
  return parsed as T;
}

/**
 * Calls the API for a file: the bytes of the answer, with the same bearer token and the same errors as `api`.
 * A file cannot be fetched with a bare link, because a link sends no bearer header (docs/milestones/M3-tickets.md).
 */
export async function apiBlob(path: string, init: ApiRequestInit = {}): Promise<Blob> {
  const response = await send(path, init);
  return response.blob();
}

/**
 * Calls the API for a stream (a `text/event-stream` answer) and returns the answer before its body is read. The same bearer
 * token and the same errors as `api`: a failed answer throws an `ApiError` at once, so a stream is only read when it started.
 * The caller reads `response.body` and aborts the call through `init.signal`.
 */
export function apiStream(path: string, init: ApiRequestInit = {}): Promise<Response> {
  return send(path, init);
}
