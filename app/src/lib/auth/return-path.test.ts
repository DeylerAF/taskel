import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { appPathOf } from './return-path.ts';

// The sign-in page takes its `next` address only as a path of this app (milestone M5-C): nothing a visitor writes in the
// address can make the app open another site.

describe('the return address of the sign-in page', () => {
  test('a path of this app, with its query, is taken as it is', () => {
    assert.equal(
      appPathOf('/oauth/consent/?request=abc-DEF_123'),
      '/oauth/consent/?request=abc-DEF_123',
    );
    assert.equal(appPathOf('/dashboard/'), '/dashboard/');
  });

  test('the fragment is dropped, so the return opens the page and not a place in it', () => {
    assert.equal(appPathOf('/tasks/#top'), '/tasks/');
  });

  test('another site is refused, however it is written', () => {
    for (const value of [
      'https://evil.example/oauth/consent/',
      'http://evil.example',
      '//evil.example/oauth/consent/',
      '/\\evil.example/',
      '\\\\evil.example\\share',
      'javascript:alert(1)',
      'data:text/html,<p>x</p>',
      'evil.example',
      'oauth/consent/',
    ]) {
      assert.equal(appPathOf(value), null, value);
    }
  });

  test('a path that only resolves to another site is refused, as a dot segment can write it', () => {
    for (const value of [
      '/.//evil.example/oauth/consent/',
      '/..//evil.example',
      '/%2e%2e//evil.example',
      '/x/..//evil.example',
      '/./..//evil.example?next=1',
    ]) {
      assert.equal(appPathOf(value), null, value);
    }
    assert.equal(
      appPathOf('/x/../dashboard/'),
      '/dashboard/',
      'a dot segment inside the app stays a path of the app',
    );
  });

  test('control characters, an empty value, a missing value and a long value are refused', () => {
    for (const value of [
      '/tasks/\n',
      '/tasks/\t',
      '/tas\u0000ks/',
      '/x\u007f',
      '',
      `/${'a'.repeat(3000)}`,
    ]) {
      assert.equal(appPathOf(value), null, JSON.stringify(value));
    }
    assert.equal(appPathOf(null), null);
    assert.equal(appPathOf(undefined), null);
  });
});
