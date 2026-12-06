import { useMutation } from '@tanstack/react-query';
import { useCallback } from 'react';
import { toast } from 'sonner';
import { updateMe } from '@/lib/api/auth';
import { useAuth } from '@/lib/auth/auth-provider';
import { useI18n } from '@/lib/i18n/i18n-provider';
import type { Locale } from '@/lib/i18n/locales';

/**
 * The language of the interface and the function that changes it. A signed-in person's choice is also saved on
 * their profile, so it follows them to every device.
 */
export function useLocaleChange(): { locale: Locale; change: (next: Locale) => void } {
  const { locale, setLocale, t } = useI18n();
  const { user, replaceUser } = useAuth();
  const { mutate } = useMutation({
    mutationFn: (next: Locale) => updateMe({ locale: next }),
    onSuccess: (updated) => replaceUser(updated),
    onError: () => toast.error(t('shell.languageNotSaved')),
  });

  const change = useCallback(
    (next: Locale) => {
      setLocale(next);
      if (user && user.locale !== next) {
        mutate(next);
      }
    },
    [setLocale, user, mutate],
  );

  return { locale, change };
}
