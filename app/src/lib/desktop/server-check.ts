// Checks that an address is a Taskel server before the desktop app keeps it (docs/milestones/M7-closing.md, Desktop):
// `/api/v1/meta` names the product, and `/healthz` answers with its version. Plain `fetch` and JSON only, so the check runs in the
// webview and in the node tests (server-check.test.ts) with a fake `fetch`.

/** Why an address is not kept: nothing answers there, or what answers is not a Taskel server. */
export type ServerProblem = 'unreachable' | 'notTaskel';

export class ServerCheckError extends Error {
  readonly problem: ServerProblem;

  constructor(problem: ServerProblem) {
    super(problem);
    this.name = 'ServerCheckError';
    this.problem = problem;
  }
}

/** The part of `fetch` that the check uses, so a test can pass its own. */
export type Fetcher = (input: string, init?: RequestInit) => Promise<Response>;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

/** The answer of `GET /api/v1/meta` of a Taskel server (the `MetaDto` of docs/SPEC.md section 3). */
export function isMetaAnswer(value: unknown): boolean {
  return (
    isRecord(value) &&
    value.name === 'Taskel' &&
    typeof value.version === 'string' &&
    typeof value.assistant_enabled === 'boolean'
  );
}

/** The answer of `GET /healthz`: `ok`, or `degraded` when the database is down (docs/SPEC.md section 3). */
export function isHealthAnswer(value: unknown): boolean {
  return (
    isRecord(value) &&
    (value.status === 'ok' || value.status === 'degraded') &&
    typeof value.version === 'string' &&
    typeof value.db === 'boolean'
  );
}

/** Reads one JSON answer. Nothing that answers at all is `unreachable`; an answer that is not JSON is `notTaskel`. */
async function readJson(fetcher: Fetcher, url: string): Promise<unknown> {
  let response: Response;
  let text: string;
  try {
    response = await fetcher(url, { cache: 'no-store', headers: { Accept: 'application/json' } });
    text = await response.text();
  } catch {
    throw new ServerCheckError('unreachable');
  }
  try {
    return JSON.parse(text) as unknown;
  } catch {
    throw new ServerCheckError('notTaskel');
  }
}

/**
 * Checks the server at `origin` (scheme, host and port). Resolves when it is a Taskel server; rejects with a
 * `ServerCheckError` otherwise. `/healthz` answers 503 while the database is down, which is still a Taskel server.
 */
export async function checkServer(origin: string, fetcher: Fetcher = fetch): Promise<void> {
  const meta = await readJson(fetcher, `${origin}/api/v1/meta`);
  if (!isMetaAnswer(meta)) {
    throw new ServerCheckError('notTaskel');
  }
  const health = await readJson(fetcher, `${origin}/healthz`);
  if (!isHealthAnswer(health)) {
    throw new ServerCheckError('notTaskel');
  }
}
