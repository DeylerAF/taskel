'use client';

import { ArrowLeft, Plus } from 'lucide-react';
import Link from 'next/link';
import { useState } from 'react';
import { toast } from 'sonner';
import { LoadingState } from '@/components/auth/session-states';
import { DetailItem } from '@/components/common/detail-item';
import { PageHeader } from '@/components/common/page-header';
import { type RowActions, RowActionButtons } from '@/components/common/row-actions';
import { EditClientDialog } from '@/components/clients/edit-client-dialog';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Skeleton } from '@/components/ui/skeleton';
import { CreateClientUserDialog } from '@/components/users/create-user-dialog';
import { EditUserDialog } from '@/components/users/edit-user-dialog';
import { InviteLinkDialog } from '@/components/users/invite-link-dialog';
import { UserTable } from '@/components/users/user-table';
import { useClient, useUpdateClient } from '@/hooks/use-clients';
import { useInviteUser, useUpdateUser, useUsers } from '@/hooks/use-users';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey, errorMessageKeyWith } from '@/lib/api/errors';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import type { ClientDto, UserDto } from '@/types/api';

/** The roles that staff may give a user of a client. */
const CLIENT_ADMIN_ROLES = ['client_admin', 'client_user'] as const;

/**
 * `/clients/view/?id=`: one client with its details and its users. Changing the client and changing its users
 * are two permissions (docs/permissions.md).
 */
export function ClientDetail({ clientId }: { clientId: string }) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const can = useCan();
  const canClient = can('clients_manage');
  const canAccounts = can('client_accounts');

  const client = useClient(clientId);
  const users = useUsers({ client_id: clientId, limit: 200 });
  const updateClient = useUpdateClient();
  const updateUser = useUpdateUser();
  const invite = useInviteUser();

  const [editingClient, setEditingClient] = useState<ClientDto | null>(null);
  const [addingUser, setAddingUser] = useState(false);
  const [editingUser, setEditingUser] = useState<UserDto | null>(null);
  const [inviteUrl, setInviteUrl] = useState<string | null>(null);

  const current = client.data;
  if (client.isError) {
    if (client.error instanceof ApiError && client.error.code === 'not_found') {
      return <ClientNotFound />;
    }
    return (
      <p role="alert" className="text-sm text-destructive">
        {t(errorMessageKey(client.error))}
      </p>
    );
  }
  if (!current) {
    return <LoadingState />;
  }

  // Arrow functions, not declarations: the narrowing of `current` above reaches them.
  const setClientActive = (active: boolean) => {
    updateClient.mutate(
      { id: current.id, body: { is_active: active } },
      {
        onSuccess: () => toast.success(t(active ? 'clients.activated' : 'clients.deactivated')),
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  };

  function setUserActive(user: UserDto, active: boolean) {
    updateUser.mutate(
      { id: user.id, body: { is_active: active } },
      {
        onSuccess: () => toast.success(t(active ? 'users.activated' : 'users.deactivated')),
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  }

  function createLink(user: UserDto) {
    invite.mutate(user.id, {
      onSuccess: (link) => setInviteUrl(link.invite_url),
      onError: (error) =>
        toast.error(t(errorMessageKeyWith(error, { conflict: 'users.linkUnavailable' }))),
    });
  }

  const clientActions: RowActions = {
    onEdit: () => setEditingClient(current),
    onActivate: current.is_active ? undefined : () => setClientActive(true),
    onDeactivate: current.is_active ? () => setClientActive(false) : undefined,
  };

  // A link needs an active client as well as an active account. Nobody deactivates their own account.
  const usersActions = canAccounts
    ? (user: UserDto): RowActions => ({
        onEdit: () => setEditingUser(user),
        onInvite: current.is_active && user.is_active ? () => createLink(user) : undefined,
        onActivate: user.is_active ? undefined : () => setUserActive(user, true),
        onDeactivate:
          user.is_active && user.id !== viewer.id ? () => setUserActive(user, false) : undefined,
      })
    : undefined;

  const userItems = users.data?.items ?? [];

  return (
    <div className="flex w-full flex-col gap-6">
      <Link
        href="/clients/"
        className="inline-flex w-fit items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
      >
        <ArrowLeft aria-hidden="true" className="size-4" />
        {t('clients.back')}
      </Link>
      <PageHeader
        title={current.name}
        actions={
          canClient ? (
            <RowActionButtons
              actions={clientActions}
              deactivateTitle={t('clients.deactivateTitle')}
              deactivateDescription={t('clients.deactivateDescription')}
            />
          ) : undefined
        }
      />
      {canClient ? null : (
        <p className="text-sm text-muted-foreground">{t('clients.readOnlyHint')}</p>
      )}

      <Card>
        <CardHeader>
          <CardTitle>{t('clients.detailInfo')}</CardTitle>
        </CardHeader>
        <CardContent>
          <dl className="grid gap-4 text-sm sm:grid-cols-2 lg:grid-cols-3">
            <DetailItem label={t('clients.slug')} value={current.slug} />
            <DetailItem
              label={t('common.status')}
              value={t(current.is_active ? 'common.active' : 'common.inactive')}
            />
            <DetailItem
              label={t('clients.columnAi')}
              value={t(current.ai_enabled ? 'clients.aiAllowed' : 'clients.aiNotAllowed')}
            />
            <DetailItem label={t('clients.columnUsers')} value={String(current.user_count)} />
            <DetailItem
              label={t('common.created')}
              value={formatDateTime(current.created_at, locale, viewer.timezone)}
            />
          </dl>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
            <div className="flex flex-col gap-1">
              <CardTitle>{t('clients.detailUsers')}</CardTitle>
              <CardDescription>{t('clients.detailUsersDescription')}</CardDescription>
            </div>
            {canAccounts ? (
              <Button onClick={() => setAddingUser(true)} disabled={!current.is_active}>
                <Plus aria-hidden="true" />
                {t('clients.addUser')}
              </Button>
            ) : null}
          </div>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          {users.isPending ? <Skeleton className="h-32 w-full" /> : null}
          {users.isError ? (
            <p role="alert" className="text-sm text-destructive">
              {t(errorMessageKey(users.error))}
            </p>
          ) : null}
          {users.isSuccess && userItems.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t('clients.noUsers')}</p>
          ) : null}
          {users.isSuccess && userItems.length > 0 ? (
            <UserTable items={userItems} showClient={false} actionsFor={usersActions} />
          ) : null}
          {users.isSuccess && users.data.total > userItems.length ? (
            <p className="text-sm text-muted-foreground">
              {t('common.limitNotice', { shown: userItems.length, total: users.data.total })}
            </p>
          ) : null}
        </CardContent>
      </Card>

      {canClient ? (
        <EditClientDialog client={editingClient} onClose={() => setEditingClient(null)} />
      ) : null}
      {canAccounts ? (
        <>
          <CreateClientUserDialog
            open={addingUser}
            onOpenChange={setAddingUser}
            client={{ id: current.id, name: current.name }}
            roles={CLIENT_ADMIN_ROLES}
            onCreated={(url) => {
              setAddingUser(false);
              setInviteUrl(url);
            }}
          />
          <EditUserDialog
            user={editingUser}
            viewerId={viewer.id}
            canChangeRole
            onClose={() => setEditingUser(null)}
          />
        </>
      ) : null}
      <InviteLinkDialog url={inviteUrl} onClose={() => setInviteUrl(null)} />
    </div>
  );
}

/** The answer for an address that names no client: unknown identifiers and identifiers that are not valid. */
export function ClientNotFound() {
  const t = useT();

  return (
    <div className="flex w-full flex-col gap-6">
      <Link
        href="/clients/"
        className="inline-flex w-fit items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
      >
        <ArrowLeft aria-hidden="true" className="size-4" />
        {t('clients.back')}
      </Link>
      <Card>
        <CardHeader>
          <CardTitle>{t('notFound.title')}</CardTitle>
          <CardDescription>{t('errors.notFound')}</CardDescription>
        </CardHeader>
      </Card>
    </div>
  );
}
