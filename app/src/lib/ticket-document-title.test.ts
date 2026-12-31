import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { APP_TITLE, ticketDocumentTitle } from './tickets.ts';

// The browser tab title of the portal ticket view (docs/SPEC.md, section 4, "Tab title", TK-1031). Run by
// `pnpm -C app test`, which scripts/gate.sh runs in the `app` part.

describe('the tab title of a ticket', () => {
  test('is the key, a middle dot between single spaces and the title', () => {
    assert.equal(
      ticketDocumentTitle({ key: 'TK-1001', title: 'The contact form goes blank' }),
      'TK-1001 · The contact form goes blank',
    );
  });

  test('keeps the title character for character', () => {
    const title = '  <b>Precio & "año"</b> ';
    assert.equal(ticketDocumentTitle({ key: 'TK-7', title }), `TK-7 · ${title}`);
  });

  test('does not shorten a long title', () => {
    const title = 'x'.repeat(500);
    assert.equal(ticketDocumentTitle({ key: 'TK-7', title }), `TK-7 · ${title}`);
  });
});

describe('the title of the other pages', () => {
  test('is Taskel', () => {
    assert.equal(APP_TITLE, 'Taskel');
  });
});
