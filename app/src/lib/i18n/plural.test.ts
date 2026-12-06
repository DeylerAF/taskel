import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { countedKey, pluralCategory } from './plural.ts';

// The plural rule of the messages (plural.ts, docs/milestones/M6-assistant.md, item 10): zero takes the plural in Spanish and in
// English, one takes the singular, and a message without a singular form keeps its plural for every count.

describe('the plural category of a count', () => {
  test('Spanish and English: one is the singular, zero and every other count the plural', () => {
    for (const locale of ['es', 'en']) {
      assert.equal(pluralCategory(1, locale), 'one', locale);
      assert.equal(pluralCategory(0, locale), 'other', locale);
      assert.equal(pluralCategory(2, locale), 'other', locale);
      assert.equal(pluralCategory(1204, locale), 'other', locale);
    }
  });
});

describe('the message key of a count', () => {
  const messages = new Set([
    'dashboard.kpi.basedOn',
    'dashboard.kpi.basedOnOne',
    'dashboard.kpi.mine',
  ]);
  const hasKey = (candidate: string) => messages.has(candidate);

  test('a singular count reads the singular message when the locale has one', () => {
    assert.equal(countedKey('dashboard.kpi.basedOn', 1, 'es', hasKey), 'dashboard.kpi.basedOnOne');
    assert.equal(countedKey('dashboard.kpi.basedOn', 1, 'en', hasKey), 'dashboard.kpi.basedOnOne');
  });

  test('zero and every other count read the plural message', () => {
    for (const count of [0, 2, 40]) {
      assert.equal(
        countedKey('dashboard.kpi.basedOn', count, 'es', hasKey),
        'dashboard.kpi.basedOn',
      );
    }
  });

  test('a message with no singular form is the plural for every count', () => {
    assert.equal(countedKey('dashboard.kpi.mine', 1, 'es', hasKey), 'dashboard.kpi.mine');
    assert.equal(countedKey('dashboard.kpi.mine', 0, 'en', hasKey), 'dashboard.kpi.mine');
  });
});
