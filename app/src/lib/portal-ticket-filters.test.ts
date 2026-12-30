import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import {
  PORTAL_TICKET_FILTER_DEFAULTS,
  portalTicketFiltersQuery,
  readPortalTicketFilters,
  type PortalTicketFilters,
} from './tickets.ts';

// The filters of the portal's ticket list, as the address holds them (TK-1030).

const read = (query: string): PortalTicketFilters =>
  readPortalTicketFilters(new URLSearchParams(query));

describe('reading the filters of an address', () => {
  test('an empty address holds the defaults', () => {
    assert.deepEqual(read(''), PORTAL_TICKET_FILTER_DEFAULTS);
    assert.deepEqual(PORTAL_TICKET_FILTER_DEFAULTS, {
      status: 'all',
      kind: 'all',
      project: 'all',
      q: '',
      unread: false,
    });
  });

  test('every valid status is read', () => {
    for (const status of ['open', 'waiting', 'resolved', 'closed']) {
      assert.equal(read(`status=${status}`).status, status);
    }
  });

  test('every valid kind is read', () => {
    for (const kind of ['bug', 'improvement', 'question']) {
      assert.equal(read(`kind=${kind}`).kind, kind);
    }
  });

  test('values that are not valid fall back to the defaults', () => {
    assert.deepEqual(read('status=bogus&kind=x&project=%%&unread=yes'), {
      ...PORTAL_TICKET_FILTER_DEFAULTS,
      project: read('project=%%').project,
    });
    assert.equal(read('status=bogus').status, 'all');
    assert.equal(read('kind=x').kind, 'all');
    assert.equal(read('unread=yes').unread, false);
    assert.equal(read('status=').status, 'all');
  });

  test('the project key is normalized', () => {
    assert.equal(read('project=%20web%20').project, 'WEB');
    assert.equal(read('project=web').project, 'WEB');
  });

  test('the search is trimmed', () => {
    assert.equal(read('q=%20factura%20').q, 'factura');
    assert.equal(read('q=').q, '');
  });

  test('unread is true only for 1', () => {
    assert.equal(read('unread=1').unread, true);
    for (const v of ['0', 'true', 'yes', '']) {
      assert.equal(read(`unread=${v}`).unread, false);
    }
  });
});

describe('writing the filters as a query', () => {
  test('the defaults leave nothing', () => {
    assert.equal(portalTicketFiltersQuery(PORTAL_TICKET_FILTER_DEFAULTS), '');
  });

  test('only the filters that differ are written, in a fixed order', () => {
    const f: PortalTicketFilters = {
      status: 'waiting',
      kind: 'bug',
      project: 'WEB',
      q: 'hola',
      unread: true,
    };
    assert.equal(portalTicketFiltersQuery(f), 'status=waiting&kind=bug&project=WEB&q=hola&unread=1');
    assert.equal(
      portalTicketFiltersQuery({ ...PORTAL_TICKET_FILTER_DEFAULTS, unread: true, status: 'open' }),
      'status=open&unread=1',
    );
  });

  test('has no leading question mark', () => {
    const q = portalTicketFiltersQuery({ ...PORTAL_TICKET_FILTER_DEFAULTS, kind: 'question' });
    assert.equal(q, 'kind=question');
  });

  test('keeps the parameters of the base that are not filters, and drops stale filters', () => {
    const base = new URLSearchParams('foo=bar&status=open&unread=1');
    const q = new URLSearchParams(
      portalTicketFiltersQuery({ ...PORTAL_TICKET_FILTER_DEFAULTS, kind: 'bug' }, base),
    );
    assert.equal(q.get('foo'), 'bar');
    assert.equal(q.get('kind'), 'bug');
    assert.equal(q.has('status'), false);
    assert.equal(q.has('unread'), false);
  });

  test('a base with only unknown parameters keeps them', () => {
    assert.equal(
      portalTicketFiltersQuery(PORTAL_TICKET_FILTER_DEFAULTS, new URLSearchParams('foo=bar')),
      'foo=bar',
    );
  });
});

describe('the round trip', () => {
  test('reading what was written gives the same filters', () => {
    const cases: PortalTicketFilters[] = [
      PORTAL_TICKET_FILTER_DEFAULTS,
      { status: 'closed', kind: 'improvement', project: 'WEB', q: 'a & b=c', unread: true },
      { ...PORTAL_TICKET_FILTER_DEFAULTS, q: 'ñandú ?#' },
      { ...PORTAL_TICKET_FILTER_DEFAULTS, status: 'resolved' },
    ];
    for (const f of cases) {
      assert.deepEqual(read(portalTicketFiltersQuery(f)), f);
    }
  });
});
