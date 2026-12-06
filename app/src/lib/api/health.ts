import { ApiError, api } from './client';

/**
 * Body of `GET /healthz`. The endpoint is infrastructure, not part of the generated API, so its
 * type is declared here (docs/SPEC.md M0-B item 4).
 */
export interface HealthResponse {
  status: string;
  version: string;
  db: boolean;
}

function isHealthResponse(value: unknown): value is HealthResponse {
  if (typeof value !== 'object' || value === null) {
    return false;
  }
  return (
    'status' in value &&
    typeof value.status === 'string' &&
    'version' in value &&
    typeof value.version === 'string' &&
    'db' in value &&
    typeof value.db === 'boolean'
  );
}

/**
 * Reads `/healthz`. The server answers 503 with the same body when the database is down, so that
 * answer is a result (`db: false`), not an error. Every other failure throws `ApiError`; its
 * `status` is 0 when the server cannot be reached.
 */
export async function getHealth(): Promise<HealthResponse> {
  let body: unknown;
  try {
    body = await api<unknown>('/healthz', { cache: 'no-store' });
  } catch (error) {
    if (error instanceof ApiError && error.status === 503 && isHealthResponse(error.body)) {
      return error.body;
    }
    throw error;
  }
  if (!isHealthResponse(body)) {
    throw new ApiError(200, 'invalid_response', 'The health endpoint sent an unexpected body.');
  }
  return body;
}
