import { expect, test } from './support/test';
import {
  type ServerUrlStore,
  normalizeServerUrl,
  storeServerUrl,
} from '../src/lib/api/server-url-policy';

// The desktop app's server address (docs/SPEC.md section 5; docs/milestones/M1-identity.md, Decisions of the security
// review). These are rules, not screens: they run without a browser, and the browser suite runs them with the others.

test('a server on the network needs https, and http is for this computer only', () => {
  expect(normalizeServerUrl('https://taskel.example.test')).toBe('https://taskel.example.test');
  expect(normalizeServerUrl(' https://taskel.example.test:8443/ ')).toBe(
    'https://taskel.example.test:8443',
  );
  expect(normalizeServerUrl('http://127.0.0.1:8787')).toBe('http://127.0.0.1:8787');
  expect(normalizeServerUrl('http://localhost:8787/')).toBe('http://localhost:8787');
  expect(normalizeServerUrl('http://[::1]:8787')).toBe('http://[::1]:8787');
});

test('plain http is refused for every other host, and so is any address that is not a bare origin', () => {
  // A token sent to these in clear text would cross the network.
  expect(normalizeServerUrl('http://192.168.10.5:8787')).toBeNull();
  expect(normalizeServerUrl('http://taskel.example.test')).toBeNull();
  expect(normalizeServerUrl('http://127.0.0.2:8787')).toBeNull();
  expect(normalizeServerUrl('ftp://taskel.example.test')).toBeNull();
  // Not a bare origin: a path, a query, a fragment or credentials.
  expect(normalizeServerUrl('https://taskel.example.test/api')).toBeNull();
  expect(normalizeServerUrl('https://taskel.example.test/?x=1')).toBeNull();
  expect(normalizeServerUrl('https://taskel.example.test/#x')).toBeNull();
  expect(normalizeServerUrl('https://ana:secret@taskel.example.test')).toBeNull();
  expect(normalizeServerUrl('not an address')).toBeNull();
});

/** A store in memory, with the calls it received, so the rule can be read without a browser. */
function memoryStore(initial: { url: string | null; token: string | null }) {
  const values = { url: initial.url, token: initial.token };
  const calls: string[] = [];
  const store: ServerUrlStore = {
    readServerUrl: () => values.url,
    writeServerUrl: (url) => {
      calls.push('write-url');
      values.url = url;
    },
    forgetToken: () => {
      calls.push('forget-token');
      values.token = null;
    },
  };
  return { store, values, calls };
}

test('changing the server address forgets the session token before the new address is kept', () => {
  const memory = memoryStore({ url: 'https://old.example.test', token: 'qds_old_token' });

  storeServerUrl(memory.store, 'https://new.example.test');

  expect(memory.values.token).toBeNull();
  expect(memory.values.url).toBe('https://new.example.test');
  expect(memory.calls).toEqual(['forget-token', 'write-url']);
});

test('the default address and any other change also forget the token, the same address keeps it', () => {
  const custom = memoryStore({ url: 'https://old.example.test', token: 'qds_old_token' });
  storeServerUrl(custom.store, null);
  expect(custom.values.token).toBeNull();
  expect(custom.values.url).toBeNull();

  const same = memoryStore({ url: 'https://same.example.test', token: 'qds_kept' });
  storeServerUrl(same.store, 'https://same.example.test');
  expect(same.values.token).toBe('qds_kept');
  expect(same.calls).toEqual(['write-url']);
});
