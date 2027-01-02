import type { MessageKey } from '@/lib/i18n/i18n-provider';
import type { Permission } from '@/types/api';

/** The sections of the administration area, each with the permission that opens it (docs/permissions.md). */
export const ADMINISTRATION_SECTIONS: readonly {
  href: string;
  label: MessageKey;
  permission: Permission;
}[] = [
  {
    href: '/settings/administration/ai-models/',
    label: 'administration.aiModels',
    permission: 'integrations_manage',
  },
  {
    href: '/settings/administration/agents/',
    label: 'administration.agents',
    permission: 'integrations_manage',
  },
  {
    href: '/settings/administration/webhooks/',
    label: 'administration.webhooks',
    permission: 'integrations_manage',
  },
  {
    href: '/settings/administration/profiles/',
    label: 'administration.profiles',
    permission: 'team_manage',
  },
];
