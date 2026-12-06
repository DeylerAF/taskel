import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { isPublicHttpsAddress } from './address.ts';
import { answerAddressOf, consentAddressOf, requestIdOf } from './consent.ts';
import { accessSentenceKeys } from './grants.ts';

// The consent page takes its request id from the address, and it sends the browser only where the server answered (milestone
// M5-C). These tests cover the rules of the page without a browser.

describe('the request id of the consent address', () => {
  test('a base64url id of the length the server draws is taken', () => {
    const id = 'aB3_-xyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_';
    assert.equal(requestIdOf(id), id);
  });

  test('a missing, short, long or foreign id is refused, so no call is made for it', () => {
    for (const value of [
      null,
      '',
      'short',
      'x'.repeat(129),
      'has space in it 1234567',
      'a/b/c/d/e/f/g/h/i/j',
    ]) {
      assert.equal(requestIdOf(value), null, String(value));
    }
  });

  test('the consent address of a request carries its id, escaped as a query value', () => {
    assert.equal(
      consentAddressOf('aB3_-xyzABCDEFGHIJKLMNOP'),
      '/oauth/consent/?request=aB3_-xyzABCDEFGHIJKLMNOP',
    );
  });
});

describe('the address the browser goes to after an answer', () => {
  test('the server answer is used exactly as it was sent', () => {
    const answer =
      'http://localhost:53123/callback?code=qdc_abc&state=s1&iss=https%3A%2F%2Fq.example';
    assert.equal(answerAddressOf(answer), answer);
    assert.equal(
      answerAddressOf('https://claude.ai/api/mcp/auth_callback?code=x'),
      'https://claude.ai/api/mcp/auth_callback?code=x',
    );
    assert.equal(answerAddressOf('http://localhost:9'), 'http://localhost:9');
  });

  test('a script, data or file address, and a text that is no address, are refused', () => {
    for (const value of [
      'javascript:alert(1)',
      'data:text/html,hi',
      'file:///etc/passwd',
      'not an address',
      '',
      '/relative',
    ]) {
      assert.equal(answerAddressOf(value), null, value);
    }
  });
});

describe('the scopes of a request in words', () => {
  test('mcp is the access to the tools; offline_access adds the lasting connection', () => {
    assert.deepEqual(accessSentenceKeys(['mcp']), ['oauth.scope.mcp']);
    assert.deepEqual(accessSentenceKeys(['mcp', 'offline_access']), [
      'oauth.scope.mcp',
      'oauth.scope.offline',
    ]);
    assert.deepEqual(accessSentenceKeys(['offline_access', 'mcp']), [
      'oauth.scope.mcp',
      'oauth.scope.offline',
    ]);
  });

  test('a scope without a sentence adds nothing to the page', () => {
    assert.deepEqual(accessSentenceKeys(['other']), []);
    assert.deepEqual(accessSentenceKeys([]), []);
  });
});

describe('the spelling check of the MCP address', () => {
  test('a public name over https is public', () => {
    assert.equal(isPublicHttpsAddress('https://taskel.example.com/mcp'), true);
    assert.equal(isPublicHttpsAddress('https://Taskel.Example.COM./mcp'), true);
    assert.equal(isPublicHttpsAddress('https://q.empresa.es:8443/mcp'), true);
  });

  test('plain http, a loopback or local name, an IP literal and a one-label name are not public', () => {
    for (const value of [
      'http://taskel.example.com/mcp',
      'http://localhost:8787/mcp',
      'https://localhost:8787/mcp',
      'https://127.0.0.1:8787/mcp',
      'https://192.168.1.20/mcp',
      'https://[::1]:8787/mcp',
      'https://taskel.corp.local/mcp',
      'https://taskel.internal/mcp',
      'https://intranet/mcp',
      'not a url',
    ]) {
      assert.equal(isPublicHttpsAddress(value), false, value);
    }
  });
});
