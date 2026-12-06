import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import {
  MAX_SHOWN_REQUESTS,
  isReplacedRequest,
  shownRequestsOf,
  withShownRequest,
} from './shown-requests.ts';

// The consent page keeps the ids it showed in this browser, so that a request which a newer connection replaced says so (milestone
// M7-0A, item 8). These tests cover the list without a browser; the browser test runs in the suite (app/e2e/oauth.spec.ts).

const A = 'aB3_-xyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_';
const B = 'bB3_-xyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_';
const C = 'cB3_-xyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_';

describe('the stored list of shown requests', () => {
  test('a missing or broken value is an empty list', () => {
    assert.deepEqual(shownRequestsOf(null), []);
    assert.deepEqual(shownRequestsOf(''), []);
    assert.deepEqual(shownRequestsOf('{not json'), []);
    assert.deepEqual(shownRequestsOf(JSON.stringify({ [A]: 1 })), []);
    assert.deepEqual(shownRequestsOf(JSON.stringify('x'.repeat(40))), []);
  });

  test('only request ids are kept, once each, in their order', () => {
    const stored = JSON.stringify([A, 'short', 42, B, A, null, 'has space in it 1234567', C]);
    assert.deepEqual(shownRequestsOf(stored), [A, B, C]);
  });

  test('the list keeps at most the newest shown requests', () => {
    const ids = Array.from(
      { length: MAX_SHOWN_REQUESTS + 5 },
      (_, index) => `${String.fromCharCode(97 + index)}${A.slice(1)}`,
    );
    const kept = shownRequestsOf(JSON.stringify(ids));
    assert.equal(kept.length, MAX_SHOWN_REQUESTS);
    assert.deepEqual(kept, ids.slice(0, MAX_SHOWN_REQUESTS));
  });

  test('a request that is shown again moves to the front, and the list stays free of duplicates', () => {
    assert.deepEqual(withShownRequest([B, A], A), [A, B]);
    assert.deepEqual(withShownRequest([], A), [A]);
    assert.deepEqual(withShownRequest([A, B], C), [C, A, B]);
  });

  test('the list written by withShownRequest is read back as it was written', () => {
    const written = withShownRequest(withShownRequest([], A), B);
    assert.deepEqual(shownRequestsOf(JSON.stringify(written)), [B, A]);
  });
});

describe('a request that a newer one of the same browser replaced', () => {
  test('a request with a newer request shown after it was replaced', () => {
    assert.equal(isReplacedRequest([B, A], A), true);
    assert.equal(isReplacedRequest([C, B, A], A), true);
  });

  test('the newest shown request is not replaced, and neither is one never shown here', () => {
    assert.equal(isReplacedRequest([A], A), false);
    assert.equal(isReplacedRequest([A, B], A), false);
    assert.equal(isReplacedRequest([B, A], C), false);
    assert.equal(isReplacedRequest([], A), false);
  });
});
