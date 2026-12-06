'use client';

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useSyncExternalStore,
  type ReactNode,
} from 'react';
import en from '@/messages/en.json';
import es from '@/messages/es.json';
import { readStorage, subscribeStorage, writeStorage } from '@/lib/storage';
import { DEFAULT_LOCALE, LOCALE_STORAGE_KEY, isLocale, type Locale } from './locales';
import { countedKey } from './plural';

/** Every message key. `es.json` is the reference; `en.json` must provide the same keys. */
export type MessageKey = keyof typeof es;

type Messages = Record<MessageKey, string>;
type MessageVars = Record<string, string | number>;

/** The translator type, for helpers outside React components (form schemas take it as an argument). */
export type Translate = (key: MessageKey, vars?: MessageVars) => string;

const MESSAGES: Record<Locale, Messages> = { es, en };

interface I18nContextValue {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  t: (key: MessageKey, vars?: MessageVars) => string;
}

const I18nContext = createContext<I18nContextValue | null>(null);

function readLocale(): Locale {
  const stored = readStorage(LOCALE_STORAGE_KEY);
  return isLocale(stored) ? stored : DEFAULT_LOCALE;
}

function serverLocale(): Locale {
  return DEFAULT_LOCALE;
}

/** Replaces `{name}` placeholders with the given values. */
function interpolate(template: string, vars?: MessageVars): string {
  if (!vars) {
    return template;
  }
  return template.replace(/\{(\w+)\}/g, (placeholder, name: string) =>
    name in vars ? String(vars[name]) : placeholder,
  );
}

export function I18nProvider({ children }: { children: ReactNode }) {
  // The locale is client state (a static export has no locale routing). The server and the first
  // client render both use the default, so hydration matches the prerendered HTML.
  const locale = useSyncExternalStore(subscribeStorage, readLocale, serverLocale);

  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);

  const setLocale = useCallback((next: Locale) => {
    writeStorage(LOCALE_STORAGE_KEY, next);
  }, []);

  const value = useMemo<I18nContextValue>(() => {
    const messages = MESSAGES[locale];
    return {
      locale,
      setLocale,
      t: (key, vars) => interpolate(messages[key], vars),
    };
  }, [locale, setLocale]);

  return <I18nContext value={value}>{children}</I18nContext>;
}

export function useI18n(): I18nContextValue {
  const context = useContext(I18nContext);
  if (!context) {
    throw new Error('useI18n must be used inside I18nProvider');
  }
  return context;
}

/** The translator: `t('area.key')` or `t('area.key', { name })`. */
export function useT(): I18nContextValue['t'] {
  return useI18n().t;
}

/**
 * The message of a count in a locale: its singular form (`<key>One`) for a singular count, its plural otherwise, by the locale's
 * plural rule (`plural.ts`). Pass the count as the `count` variable of the message as well.
 */
export function countKey(key: MessageKey, count: number, locale: Locale): MessageKey {
  // `hasKey` has checked the key in the locale's file, so the answer is a message key.
  return countedKey(key, count, locale, (candidate) => candidate in MESSAGES[locale]) as MessageKey;
}
