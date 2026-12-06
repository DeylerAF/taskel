'use client';

import Link from 'next/link';
import { type MessageKey, useT } from '@/lib/i18n/i18n-provider';
import { cn } from '@/lib/utils';

export interface SectionEntry {
  href: string;
  label: MessageKey;
  /** True for the section that the open page belongs to. */
  active: boolean;
}

/** The row of sections of a settings page: links under a rule, the open section underlined. `label` names the navigation. */
export function SectionNav({ label, entries }: { label: string; entries: SectionEntry[] }) {
  const t = useT();

  return (
    <nav aria-label={label} className="flex flex-wrap gap-1 border-b border-border">
      {entries.map((entry) => (
        <Link
          key={entry.href}
          href={entry.href}
          aria-current={entry.active ? 'page' : undefined}
          className={cn(
            '-mb-px border-b-2 px-3 py-2 text-sm font-medium transition-colors',
            entry.active
              ? 'border-primary text-foreground'
              : 'border-transparent text-muted-foreground hover:text-foreground',
          )}
        >
          {t(entry.label)}
        </Link>
      ))}
    </nav>
  );
}
