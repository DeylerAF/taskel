'use client';

import { UserPlus } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { PageHeader } from '@/components/common/page-header';
import type { RowActions } from '@/components/common/row-actions';
import { Button } from '@/components/ui/button';
import { Skeleton } from '@/components/ui/skeleton';
import { CreateClientUserDialog } from '@/components/users/create-user-dialog';
import { EditUserDialog } from '@/components/users/edit-user-dialog';
import { InviteLinkDialog } from '@/components/users/invite-link-dialog';
import {
  EMPTY_USER_FILTERS,
  UserFilterBar,
  type UserFilterValues,
} from '@/components/users/user-filters';
import { UserTable } from '@/components/users/user-table';
import { useDebouncedValue } from '@/hooks/use-debounced-value';
import { useInviteUser, useUpdateUser, useUsers } from '@/hooks/use-users';
import { activeParam } from '@/lib/accounts';
import { errorMessageKey, errorMessageKeyWith } from '@/lib/api/errors';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import type { ClientDto, UserDto } from '@/types/api';

const NO_CLIENTS: ClientDto[] = [];
const CLIENT_USER_ROLES = ['client_user'] as const;

/**
 * `/portal/users/`: the people of the client, for its client administrators. The server limits the list to the
 * client, and a client admin invites, renames and (de)activates client users only. Other administrators of the client
 * have no action on their row (docs/milestones/M1-identity.md, Permissions).
 */
export function PortalUsersPanel() {
  const t = useT();
  const viewer = useCurrentUser();

  const [values, setValues] = useState<UserFilterValues>(EMPTY_USER_FILTERS);
  const search = useDebouncedValue(values.search.trim(), 300);
  const users = useUsers({
    q: search === '' ? undefined : search,
    active: activeParam(values.status),
    limit: 200,
  });
  const update = useUpdateUser();
  const invite = useInviteUser();

  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<UserDto | null>(null);
  const [inviteUrl, setInviteUrl] = useState<string | null>(null);

  const clientName = viewer.client_name ?? '';
  const clientId = viewer.client_id ?? '';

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

  const actionsFor = (user: UserDto): RowActions => {
    if (user.role !== 'client_user') {
      return {};
    }
    return {
      onEdit: () => setEditing(user),
      // A client admin issues first-password links only. A reset (an account with a password) is for staff: the server
      // answers it `forbidden`, so the button is not shown.
      onInvite: user.is_active && !user.has_password ? () => createLink(user) : undefined,
      onActivate: user.is_active ? undefined : () => setActive(user, true),
      onDeactivate: user.is_active ? () => setActive(user, false) : undefined,
    };
  };

  const items = users.data?.items ?? [];

  return (
    <div className="flex w-full flex-col gap-6">
      <PageHeader
        title={t('users.portalTitle', { client: clientName })}
        description={t('users.portalDescription')}
        actions={
          <Button onClick={() => setCreating(true)}>
            <UserPlus aria-hidden="true" />
            {t('users.new')}
          </Button>
        }
      />
      <UserFilterBar values={values} onChange={setValues} staff={false} clients={NO_CLIENTS} />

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
        <UserTable items={items} showClient={false} actionsFor={actionsFor} />
      ) : null}
      {users.isSuccess && users.data.total > items.length ? (
        <p className="text-sm text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: users.data.total })}
        </p>
      ) : null}

      <CreateClientUserDialog
        open={creating}
        onOpenChange={setCreating}
        client={{ id: clientId, name: clientName }}
        roles={CLIENT_USER_ROLES}
        onCreated={(url) => {
          setCreating(false);
          setInviteUrl(url);
        }}
      />
      <EditUserDialog
        user={editing}
        viewerId={viewer.id}
        canChangeRole={false}
        onClose={() => setEditing(null)}
      />
      <InviteLinkDialog url={inviteUrl} onClose={() => setInviteUrl(null)} />
    </div>
  );
}
