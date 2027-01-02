'use client';

import { UserPlus } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { PageHeader } from '@/components/common/page-header';
import type { RowActions } from '@/components/common/row-actions';
import { Button } from '@/components/ui/button';
import { Skeleton } from '@/components/ui/skeleton';
import { CreateUserDialog } from '@/components/users/create-user-dialog';
import { EditUserDialog } from '@/components/users/edit-user-dialog';
import { InviteLinkDialog } from '@/components/users/invite-link-dialog';
import {
  EMPTY_USER_FILTERS,
  UserFilterBar,
  type UserFilterValues,
} from '@/components/users/user-filters';
import { UserTable } from '@/components/users/user-table';
import { useClients } from '@/hooks/use-clients';
import { useDebouncedValue } from '@/hooks/use-debounced-value';
import { useProfiles } from '@/hooks/use-profiles';
import { useInviteUser, useUpdateUser, useUsers } from '@/hooks/use-users';
import { activeParam } from '@/lib/accounts';
import { errorMessageKey, errorMessageKeyWith } from '@/lib/api/errors';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import type { UserDto } from '@/types/api';

/**
 * `/users/`: the accounts of staff and of the clients. Whoever manages the team, or the
 * accounts of the clients, creates, edits, sends links and deactivates them; the others read the list (docs/permissions.md).
 */
export function UsersPanel() {
  const t = useT();
  const viewer = useCurrentUser();
  const can = useCan();
  const team = can('team_manage');
  const canManage = team || can('client_accounts');
  const profiles = useProfiles(team);

  const [values, setValues] = useState<UserFilterValues>(EMPTY_USER_FILTERS);
  const search = useDebouncedValue(values.search.trim(), 300);
  const users = useUsers({
    q: search === '' ? undefined : search,
    kind: values.kind === 'all' ? undefined : values.kind,
    client_id: values.clientId === 'all' ? undefined : values.clientId,
    active: activeParam(values.status),
    // Agents are managed in the administration (docs/agents.md), not here.
    agent: false,
    limit: 200,
  });
  const clients = useClients({ limit: 200 });
  const update = useUpdateUser();
  const invite = useInviteUser();

  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<UserDto | null>(null);
  const [inviteUrl, setInviteUrl] = useState<string | null>(null);

  const clientList = clients.data?.items ?? [];
  const activeClients = clientList.filter((client) => client.is_active);
  const closedClientIds = new Set(
    clientList.filter((client) => !client.is_active).map((client) => client.id),
  );
  // A link can be issued only for an account that can sign in (the server answers conflict otherwise).
  const canInvite = (user: UserDto) =>
    user.is_active && (user.client_id === null || !closedClientIds.has(user.client_id));

  function createLink(user: UserDto) {
    invite.mutate(user.id, {
      onSuccess: (link) => setInviteUrl(link.invite_url),
      onError: (error) =>
        toast.error(t(errorMessageKeyWith(error, { conflict: 'users.linkUnavailable' }))),
    });
  }

  function setActive(user: UserDto, active: boolean) {
    update.mutate(
      { id: user.id, body: { is_active: active } },
      {
        onSuccess: () => toast.success(t(active ? 'users.activated' : 'users.deactivated')),
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  }

  /** Nobody manages the account of somebody who may do more than they may (docs/permissions.md). */
  const mayManage = (user: UserDto): boolean =>
    user.kind === 'client'
      ? can('client_accounts')
      : team &&
        (profiles.data?.items ?? []).some(
          (profile) =>
            profile.id === user.access?.profile_id && profile.permissions.every((one) => can(one)),
        );

  // Nobody deactivates their own account (the server refuses it, so the button is not shown).
  const actionsFor = canManage
    ? (user: UserDto): RowActions =>
        mayManage(user)
          ? {
              onEdit: () => setEditing(user),
              onInvite: canInvite(user) ? () => createLink(user) : undefined,
              onActivate: user.is_active ? undefined : () => setActive(user, true),
              onDeactivate:
                user.is_active && user.id !== viewer.id ? () => setActive(user, false) : undefined,
            }
          : {}
    : undefined;

  const items = users.data?.items ?? [];

  return (
    <div className="flex w-full flex-col gap-6">
      <PageHeader
        title={t('users.title')}
        description={t('users.description')}
        actions={
          canManage ? (
            <Button onClick={() => setCreating(true)}>
              <UserPlus aria-hidden="true" />
              {t('users.new')}
            </Button>
          ) : undefined
        }
      />
      {canManage ? null : (
        <p className="text-sm text-muted-foreground">{t('users.readOnlyHint')}</p>
      )}
      <UserFilterBar values={values} onChange={setValues} staff clients={clientList} />

      {users.isPending ? <Skeleton className="h-48 w-full" /> : null}
      {users.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {t(errorMessageKey(users.error))}
        </p>
      ) : null}
      {users.isSuccess && items.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('common.noResults')}</p>
      ) : null}
      {users.isSuccess && items.length > 0 ? (
        <UserTable items={items} showClient actionsFor={actionsFor} />
      ) : null}
      {users.isSuccess && users.data.total > items.length ? (
        <p className="text-sm text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: users.data.total })}
        </p>
      ) : null}

      {canManage ? (
        <>
          <CreateUserDialog
            open={creating}
            onOpenChange={setCreating}
            clients={activeClients}
            onCreated={(url) => {
              setCreating(false);
              setInviteUrl(url);
            }}
          />
          <EditUserDialog
            user={editing}
            viewerId={viewer.id}
            canChangeRole
            onClose={() => setEditing(null)}
          />
        </>
      ) : null}
      <InviteLinkDialog url={inviteUrl} onClose={() => setInviteUrl(null)} />
    </div>
  );
}
