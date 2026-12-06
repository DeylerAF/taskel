'use client';

import Link from 'next/link';
import { useRouter } from 'next/navigation';
import { useTheme } from 'next-themes';
import { CircleUserRound, LogOut, UserRound } from 'lucide-react';
import { Button } from '@/components/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useLocaleChange } from '@/hooks/use-locale-change';
import { useMounted } from '@/hooks/use-mounted';
import { useAuth } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import { LOCALES, isLocale } from '@/lib/i18n/locales';
import { LANGUAGE_LABEL_KEYS } from '@/lib/labels';

const THEME_OPTIONS = [
  { value: 'light', label: 'shell.themeLight' },
  { value: 'dark', label: 'shell.themeDark' },
  { value: 'system', label: 'shell.themeSystem' },
] as const;

/**
 * The menu of the top bar: the account, the profile, the language, the theme and sign-out. The language is saved
 * on the profile, and the theme stays on this device.
 */
export function UserMenu() {
  const t = useT();
  const router = useRouter();
  const mounted = useMounted();
  const { theme, setTheme } = useTheme();
  const { locale, change } = useLocaleChange();
  const { user, signOut } = useAuth();

  async function handleSignOut() {
    await signOut();
    router.replace('/login/');
  }

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" className="gap-2 px-2" aria-label={t('shell.userMenu')}>
          <CircleUserRound aria-hidden="true" />
          <span className="hidden max-w-40 truncate text-sm font-medium sm:inline">
            {user?.name}
          </span>
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-64">
        <DropdownMenuLabel className="flex flex-col gap-0.5 py-2 font-normal">
          <span className="truncate text-sm font-medium text-foreground">{user?.name}</span>
          <span className="truncate text-xs text-muted-foreground">{user?.email}</span>
        </DropdownMenuLabel>
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link href="/settings/profile/">
            <UserRound aria-hidden="true" />
            {t('shell.profile')}
          </Link>
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuLabel>{t('shell.language')}</DropdownMenuLabel>
        <DropdownMenuRadioGroup
          value={locale}
          onValueChange={(value) => {
            if (isLocale(value)) {
              change(value);
            }
          }}
        >
          {LOCALES.map((item) => (
            <DropdownMenuRadioItem key={item} value={item}>
              {t(LANGUAGE_LABEL_KEYS[item])}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuLabel>{t('shell.theme')}</DropdownMenuLabel>
        <DropdownMenuRadioGroup
          value={mounted ? (theme ?? 'system') : 'system'}
          onValueChange={(value) => setTheme(value)}
        >
          {THEME_OPTIONS.map((item) => (
            <DropdownMenuRadioItem key={item.value} value={item.value}>
              {t(item.label)}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          onSelect={() => {
            void handleSignOut();
          }}
        >
          <LogOut aria-hidden="true" />
          {t('shell.signOut')}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
