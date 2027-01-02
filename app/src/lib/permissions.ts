import type { MessageKey, Translate } from '@/lib/i18n/i18n-provider';
import type { AccessDto, Permission, ProfileDto } from '@/types/api';

// The words of the permissions of the team (docs/permissions.md). The server decides every rule and checks it again.

/** Every permission, in the order the profiles show them. */
export const PERMISSIONS = [
  'tickets_work',
  'tickets_reply',
  'tasks_work',
  'projects_manage',
  'reports_view',
  'time_manage',
  'client_accounts',
  'clients_manage',
  'releases_authorize',
  'team_manage',
  'integrations_manage',
] as const satisfies readonly Permission[];

export const PERMISSION_LABEL_KEYS: Record<Permission, MessageKey> = {
  tickets_work: 'permission.ticketsWork',
  tickets_reply: 'permission.ticketsReply',
  tasks_work: 'permission.tasksWork',
  projects_manage: 'permission.projectsManage',
  reports_view: 'permission.reportsView',
  time_manage: 'permission.timeManage',
  client_accounts: 'permission.clientAccounts',
  clients_manage: 'permission.clientsManage',
  releases_authorize: 'permission.releasesAuthorize',
  team_manage: 'permission.teamManage',
  integrations_manage: 'permission.integrationsManage',
};

export const PERMISSION_HINT_KEYS: Record<Permission, MessageKey> = {
  tickets_work: 'permission.ticketsWorkHint',
  tickets_reply: 'permission.ticketsReplyHint',
  tasks_work: 'permission.tasksWorkHint',
  projects_manage: 'permission.projectsManageHint',
  reports_view: 'permission.reportsViewHint',
  time_manage: 'permission.timeManageHint',
  client_accounts: 'permission.clientAccountsHint',
  clients_manage: 'permission.clientsManageHint',
  releases_authorize: 'permission.releasesAuthorizeHint',
  team_manage: 'permission.teamManageHint',
  integrations_manage: 'permission.integrationsManageHint',
};

/** The permissions that reach the whole company: a person with one of them has no limited scope. */
const WHOLE_SCOPE: readonly Permission[] = ['team_manage', 'integrations_manage'];

export function needsWholeScope(permissions: readonly Permission[]): boolean {
  return permissions.some((permission) => WHOLE_SCOPE.includes(permission));
}

const BUILTIN_LABEL_KEYS: Partial<Record<string, MessageKey>> = {
  admin: 'profiles.admin',
  support: 'profiles.support',
  developer: 'profiles.developer',
  reader: 'profiles.reader',
  member: 'profiles.member',
};

/** The name of a profile: the ones that come with Taskel are named in the language of the person. */
function nameOf(builtin: string | null, name: string, t: Translate): string {
  const key = builtin === null ? undefined : BUILTIN_LABEL_KEYS[builtin];
  return key ? t(key) : name;
}

export function profileName(profile: ProfileDto, t: Translate): string {
  return nameOf(profile.builtin, profile.name, t);
}

/** The access of a person in a few words: the profile, and whether it covers only a part of the company. */
export function accessText(access: AccessDto, t: Translate): string {
  const name = nameOf(access.profile_builtin, access.profile_name, t);
  return access.scope.all ? name : t('access.partial', { profile: name });
}
