import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, test } from 'node:test';

// The two message files change together (docs/SPEC.md section 4, i18n): the same keys in both, and every singular message
// (`<key>One`, docs/milestones/M6-assistant.md, item 10) with its plural `<key>` in the same file and the same placeholders.

const MESSAGES = {
  es: path.resolve(import.meta.dirname, '../../messages/es.json'),
  en: path.resolve(import.meta.dirname, '../../messages/en.json'),
} as const;

/** The messages of one file, by key. */
function messagesOf(file: string): Record<string, string> {
  return JSON.parse(readFileSync(file, 'utf8')) as Record<string, string>;
}

/** The names of the `{name}` placeholders of a message, sorted. */
function placeholdersOf(message: string): string[] {
  return [...message.matchAll(/\{(\w+)\}/g)].map((match) => match[1]).sort();
}

const es = messagesOf(MESSAGES.es);
const en = messagesOf(MESSAGES.en);

describe('the message files', () => {
  test('both files hold the same keys', () => {
    assert.deepEqual(Object.keys(en).sort(), Object.keys(es).sort());
  });

  for (const [locale, messages] of [
    ['es', es],
    ['en', en],
  ] as const) {
    test(`every singular message of ${locale} has its plural in the same file, with the same placeholders`, () => {
      const singulars = Object.keys(messages).filter((key) => key.endsWith('One'));
      assert.ok(singulars.length > 0, 'the files hold singular messages');
      for (const singular of singulars) {
        const plural = singular.slice(0, -'One'.length);
        assert.ok(plural in messages, `${locale}: ${singular} has no plural ${plural}`);
        assert.deepEqual(
          placeholdersOf(messages[singular]),
          placeholdersOf(messages[plural]),
          `${locale}: ${singular} and ${plural} name different placeholders`,
        );
      }
    });
  }

  test('the singular of the basis of a response time is the singular of its plural in both languages', () => {
    assert.match(es['dashboard.kpi.basedOnOne'], /^Sobre \{count\} ticket$/);
    assert.match(en['dashboard.kpi.basedOnOne'], /^Based on \{count\} ticket$/);
  });
});
