import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { ServerCheckError, checkServer, isHealthAnswer, isMetaAnswer } from './server-check.ts';

// The address check of the desktop app (docs/milestones/M7-closing.md, Desktop): an address is kept only when it answers as a
// Taskel server. These tests run with a fake `fetch`, so they need no server and no browser.

const META = { name: 'Taskel', version: '0.1.0', assistant_enabled: false };
const HEALTH = { status: 'ok', version: '0.1.0', db: true };

/** A fake `fetch` that answers each path from a table: a status and a body, or `unreachable`. */
function fakeFetch(answers: Record<string, { status: number; body: string } | 'unreachable'>) {
  const asked: string[] = [];
  const fetcher = (input: string) => {
    asked.push(input);
    const path = new URL(input).pathname;
    const answer = answers[path];
    if (answer === undefined || answer === 'unreachable') {
      return Promise.reject(new TypeError('connection refused'));
    }
    return Promise.resolve(new Response(answer.body, { status: answer.status }));
  };
  return { fetcher, asked };
}

const JSON_BODY = (value: unknown) => JSON.stringify(value);

describe('the answers of a Taskel server', () => {
  test('the meta answer names the product and is the only one that does', () => {
    assert.equal(isMetaAnswer(META), true);
    assert.equal(isMetaAnswer({ ...META, name: 'Another product' }), false);
    assert.equal(isMetaAnswer({ name: 'Taskel' }), false);
    assert.equal(isMetaAnswer(null), false);
  });

  test('the health answer reports ok or degraded with a version and the database state', () => {
    assert.equal(isHealthAnswer(HEALTH), true);
    assert.equal(isHealthAnswer({ ...HEALTH, status: 'degraded', db: false }), true);
    assert.equal(isHealthAnswer({ ...HEALTH, status: 'down' }), false);
    assert.equal(isHealthAnswer({ status: 'ok' }), false);
  });
});

describe('the check of an address', () => {
  test('a Taskel server is kept, and both of its answers are asked for', async () => {
    const { fetcher, asked } = fakeFetch({
      '/api/v1/meta': { status: 200, body: JSON_BODY(META) },
      '/healthz': { status: 200, body: JSON_BODY(HEALTH) },
    });
    await checkServer('https://taskel.example.test', fetcher);
    assert.deepEqual(asked, [
      'https://taskel.example.test/api/v1/meta',
      'https://taskel.example.test/healthz',
    ]);
  });

  test('a server whose database is down is still a Taskel server', async () => {
    const { fetcher } = fakeFetch({
      '/api/v1/meta': { status: 200, body: JSON_BODY(META) },
      '/healthz': {
        status: 503,
        body: JSON_BODY({ status: 'degraded', version: '0.1.0', db: false }),
      },
    });
    await checkServer('http://127.0.0.1:8787', fetcher);
  });

  test('an address that answers nothing is unreachable', async () => {
    const { fetcher } = fakeFetch({ '/api/v1/meta': 'unreachable' });
    await assert.rejects(checkServer('http://127.0.0.1:1', fetcher), (error: unknown) => {
      assert.ok(error instanceof ServerCheckError);
      assert.equal(error.problem, 'unreachable');
      return true;
    });
  });

  test('an answer that is not a Taskel server is refused', async () => {
    const other = fakeFetch({
      '/api/v1/meta': { status: 200, body: JSON_BODY({ name: 'Other' }) },
    });
    await assert.rejects(
      checkServer('https://other.example.test', other.fetcher),
      (error: unknown) => {
        assert.ok(error instanceof ServerCheckError);
        assert.equal(error.problem, 'notTaskel');
        return true;
      },
    );

    const html = fakeFetch({ '/api/v1/meta': { status: 200, body: '<html>a web page</html>' } });
    await assert.rejects(
      checkServer('https://web.example.test', html.fetcher),
      (error: unknown) => {
        assert.ok(error instanceof ServerCheckError);
        assert.equal(error.problem, 'notTaskel');
        return true;
      },
    );
  });

  test('a Taskel meta answer without a healthy health answer is still refused', async () => {
    const { fetcher } = fakeFetch({
      '/api/v1/meta': { status: 200, body: JSON_BODY(META) },
      '/healthz': { status: 404, body: JSON_BODY({ error: { code: 'not_found' } }) },
    });
    await assert.rejects(checkServer('https://half.example.test', fetcher), (error: unknown) => {
      assert.ok(error instanceof ServerCheckError);
      assert.equal(error.problem, 'notTaskel');
      return true;
    });
  });
});
