'use client';

import type { ReactNode } from 'react';
import { SettingsNav } from '@/components/settings/settings-nav';
import { useT } from '@/lib/i18n/i18n-provider';

/** The settings frame: the heading and the sections of the settings, above the page of the section. */
export default function SettingsLayout({ children }: { children: ReactNode }) {
  const t = useT();

  return (
    <div className="mx-auto flex w-full max-w-3xl flex-col gap-6">
      <h1 className="text-2xl font-semibold tracking-tight">{t('nav.settings')}</h1>
      <SettingsNav />
      {children}
    </div>
  );
}
