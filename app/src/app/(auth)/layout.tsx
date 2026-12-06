'use client';

import type { ReactNode } from 'react';
import { LanguageSwitcher } from '@/components/shell/language-switcher';
import { ThemeToggle } from '@/components/shell/theme-toggle';
import { useT } from '@/lib/i18n/i18n-provider';

/** The frame of the pages for people who are not signed in yet: sign-in and invitations. */
export default function AuthLayout({ children }: { children: ReactNode }) {
  const t = useT();

  return (
    <div className="flex min-h-screen flex-col">
      <header className="flex h-14 items-center justify-between gap-3 px-4 md:px-8">
        <span className="text-base font-semibold tracking-tight">{t('app.name')}</span>
        <div className="flex items-center gap-2">
          <LanguageSwitcher />
          <ThemeToggle />
        </div>
      </header>
      <main className="flex flex-1 flex-col items-center px-4 pt-6 pb-10 md:pt-12">
        <div className="flex w-full max-w-md flex-col gap-6">{children}</div>
      </main>
    </div>
  );
}
