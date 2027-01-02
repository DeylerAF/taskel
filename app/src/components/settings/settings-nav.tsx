'use client';

import { usePathname } from 'next/navigation';
import { type SectionEntry, SectionNav } from '@/components/common/section-nav';
import { ADMINISTRATION_SECTIONS } from '@/lib/administration';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { type MessageKey, useT } from '@/lib/i18n/i18n-provider';

/**
 * The sections of the settings. Personal tokens, Claude and the connected applications are for staff only (the connections of
 * milestone M5 are staff connections); Administration is for whoever may open one of its sections.
 */
export function SettingsNav() {
  const t = useT();
  const pathname = usePathname();
  const user = useCurrentUser();
  const can = useCan();
  const administration = ADMINISTRATION_SECTIONS.find((section) => can(section.permission));

  const entry = (href: string, label: MessageKey, active = pathname === href): SectionEntry => ({
    href,
    label,
    active,
  });

  const entries: SectionEntry[] = [
    entry('/settings/profile/', 'settings.profile'),
    entry('/settings/sessions/', 'settings.sessions'),
    ...(user.kind === 'staff'
      ? [
          entry('/settings/tokens/', 'settings.tokens'),
          entry('/settings/connect-claude/', 'settings.claude'),
          entry('/settings/connected-applications/', 'settings.applications'),
        ]
      : []),
    ...(administration
      ? [
          entry(
            administration.href,
            'settings.administration',
            pathname.startsWith('/settings/administration/'),
          ),
        ]
      : []),
  ];

  return <SectionNav label={t('settings.nav')} entries={entries} />;
}
