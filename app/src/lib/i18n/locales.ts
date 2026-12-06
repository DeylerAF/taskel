export const LOCALES = ['es', 'en'] as const;

export type Locale = (typeof LOCALES)[number];

/** Spanish is the default locale (docs/SPEC.md section 4). */
export const DEFAULT_LOCALE: Locale = 'es';

export const LOCALE_STORAGE_KEY = 'qd.locale';

export function isLocale(value: unknown): value is Locale {
  return typeof value === 'string' && (LOCALES as readonly string[]).includes(value);
}
