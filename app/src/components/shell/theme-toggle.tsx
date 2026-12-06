'use client';

import { Moon, Sun } from 'lucide-react';
import { useTheme } from 'next-themes';
import { Button } from '@/components/ui/button';
import { useMounted } from '@/hooks/use-mounted';
import { useT } from '@/lib/i18n/i18n-provider';

export function ThemeToggle() {
  const t = useT();
  const mounted = useMounted();
  const { resolvedTheme, setTheme } = useTheme();
  // next-themes reads the system scheme on the client's first render but not while the page is prerendered, so a dark system
  // would draw the other icon during hydration and React would log a mismatch (#418). The icon follows the theme after mount.
  const isDark = mounted && resolvedTheme === 'dark';

  return (
    <Button
      variant="ghost"
      size="icon"
      disabled={!mounted}
      aria-label={t('shell.themeToggle')}
      title={t('shell.themeToggle')}
      onClick={() => setTheme(isDark ? 'light' : 'dark')}
    >
      {isDark ? <Sun aria-hidden="true" /> : <Moon aria-hidden="true" />}
    </Button>
  );
}
