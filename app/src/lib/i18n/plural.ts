// The plural rule of the messages (docs/SPEC.md section 4, i18n; docs/milestones/M6-assistant.md, item 10). A count has the plural
// category that the locale's rule gives it, from `Intl.PluralRules` (the CLDR rules that the ICU message format uses). A message
// with a singular form keeps it under `<key>One` in both message files: the singular is used for the category `one`, the plural
// key for every other count. A message without a singular form is the plural for every count.

const rules = new Map<string, Intl.PluralRules>();

/** The plural category of a whole count in a locale: `one`, or `other` for every other category (Spanish and English have no more). */
export function pluralCategory(count: number, locale: string): 'one' | 'other' {
  let rule = rules.get(locale);
  if (rule === undefined) {
    rule = new Intl.PluralRules(locale);
    rules.set(locale, rule);
  }
  return rule.select(count) === 'one' ? 'one' : 'other';
}

/**
 * The message key of a count: `<key>One` when the count is singular in the locale and that message exists, otherwise `key`.
 * `hasKey` tells whether a key exists in the message file of the locale.
 */
export function countedKey(
  key: string,
  count: number,
  locale: string,
  hasKey: (candidate: string) => boolean,
): string {
  const singular = `${key}One`;
  return pluralCategory(count, locale) === 'one' && hasKey(singular) ? singular : key;
}
