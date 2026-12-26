'use client';

import { usePathname } from 'next/navigation';
import type { ReactNode } from 'react';
import { ForbiddenState } from '@/components/auth/session-states';
import { type SectionEntry, SectionNav } from '@/components/common/section-nav';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { type MessageKey, useT } from '@/lib/i18n/i18n-provider';

/** The sections of the administration area. A section is one entry here and one page of its own. */
const SECTIONS: readonly { href: string; label: MessageKey }[] = [
  { href: '/settings/administration/ai-models/', label: 'administration.aiModels' },
  { href: '/settings/administration/agents/', label: 'administration.agents' },
  { href: '/settings/administration/webhooks/', label: 'administration.webhooks' },
];

/**
 * The frame of the administration area, below the settings. Only a staff administrator sees it: anyone else who opens an
 * address of the area gets the forbidden state, and the address stays as it is (docs/SPEC.md section 4).
 */
export default function AdministrationLayout({ children }: { children: ReactNode }) {
  const t = useT();
  const user = useCurrentUser();
  const pathname = usePathname();

  if (user.role !== 'admin') {
    return <ForbiddenState />;
  }

  const entries: SectionEntry[] = SECTIONS.map((section) => ({
    ...section,
    active: pathname.startsWith(section.href),
  }));

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-col gap-1">
        <h2 className="text-lg font-semibold tracking-tight">{t('administration.title')}</h2>
        <p className="text-sm text-muted-foreground">{t('administration.description')}</p>
      </div>
      <SectionNav label={t('administration.nav')} entries={entries} />
      {children}
    </div>
  );
}
