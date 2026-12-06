'use client';

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { useLocaleChange } from '@/hooks/use-locale-change';
import { useT } from '@/lib/i18n/i18n-provider';
import { LOCALES, isLocale } from '@/lib/i18n/locales';
import { LANGUAGE_LABEL_KEYS } from '@/lib/labels';

/** The language choice of the pages that have no user menu (sign-in and invitations). */
export function LanguageSwitcher() {
  const t = useT();
  const { locale, change } = useLocaleChange();

  return (
    <Select
      value={locale}
      onValueChange={(value) => {
        if (isLocale(value)) {
          change(value);
        }
      }}
    >
      <SelectTrigger size="sm" aria-label={t('shell.language')} className="w-36">
        <SelectValue />
      </SelectTrigger>
      <SelectContent align="end">
        {LOCALES.map((item) => (
          <SelectItem key={item} value={item}>
            {t(LANGUAGE_LABEL_KEYS[item])}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
