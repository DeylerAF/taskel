'use client';

import { usePathname } from 'next/navigation';
import type { ReactNode } from 'react';
import { ForbiddenState } from '@/components/auth/session-states';
import { type SectionEntry, SectionNav } from '@/components/common/section-nav';
import { ADMINISTRATION_SECTIONS } from '@/lib/administration';
import { useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';

/**
 * The frame of the administration area, below the settings. Each section needs its permission: anyone else who opens its
 * address gets the forbidden state, and the address stays as it is (docs/SPEC.md section 4).
 */
export default function AdministrationLayout({ children }: { children: ReactNode }) {
  const t = useT();
  const can = useCan();
  const pathname = usePathname();

  const sections = ADMINISTRATION_SECTIONS.filter((section) => can(section.permission));
  const closed = ADMINISTRATION_SECTIONS.some(
    (section) => pathname.startsWith(section.href) && !can(section.permission),
  );
  if (sections.length === 0 || closed) {
    return <ForbiddenState />;
  }

  const entries: SectionEntry[] = sections.map(({ href, label }) => ({
    href,
    label,
    active: pathname.startsWith(href),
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
