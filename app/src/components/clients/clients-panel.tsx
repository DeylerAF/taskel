'use client';

import { Plus } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { PageHeader } from '@/components/common/page-header';
import type { RowActions } from '@/components/common/row-actions';
import { StatusFilterSelect } from '@/components/common/status-filter-select';
import { ClientTable } from '@/components/clients/client-table';
import { CreateClientDialog } from '@/components/clients/create-client-dialog';
import { EditClientDialog } from '@/components/clients/edit-client-dialog';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Skeleton } from '@/components/ui/skeleton';
import { useClients, useUpdateClient } from '@/hooks/use-clients';
import { useDebouncedValue } from '@/hooks/use-debounced-value';
import { activeParam, type StatusFilter } from '@/lib/accounts';
import { errorMessageKey } from '@/lib/api/errors';
import { useAuth, useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import type { ClientDto } from '@/types/api';

/**
 * `/clients/`: the client organisations. Whoever manages clients edits and (de)activates them, and creates them
 * with the whole scope; the others read the list (docs/permissions.md).
 */
export function ClientsPanel() {
  const t = useT();
  const { scopeAll } = useAuth();
  const canManage = useCan()('clients_manage');

  const [search, setSearch] = useState('');
  const [status, setStatus] = useState<StatusFilter>('all');
  const query = useDebouncedValue(search.trim(), 300);
  const clients = useClients({
    q: query === '' ? undefined : query,
    active: activeParam(status),
    limit: 200,
  });
  const update = useUpdateClient();

  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<ClientDto | null>(null);

  function setActive(client: ClientDto, active: boolean) {
    update.mutate(
      { id: client.id, body: { is_active: active } },
      {
        onSuccess: () => toast.success(t(active ? 'clients.activated' : 'clients.deactivated')),
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  }

  const actionsFor = canManage
    ? (client: ClientDto): RowActions => ({
        onEdit: () => setEditing(client),
        onActivate: client.is_active ? undefined : () => setActive(client, true),
        onDeactivate: client.is_active ? () => setActive(client, false) : undefined,
      })
    : undefined;

  const items = clients.data?.items ?? [];

  return (
    <div className="flex w-full flex-col gap-6">
      <PageHeader
        title={t('clients.title')}
        description={t('clients.description')}
        actions={
          canManage && scopeAll ? (
            <Button onClick={() => setCreating(true)}>
              <Plus aria-hidden="true" />
              {t('clients.new')}
            </Button>
          ) : undefined
        }
      />
      {canManage ? null : (
        <p className="text-sm text-muted-foreground">{t('clients.readOnlyHint')}</p>
      )}

      <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-end">
        <div className="flex flex-col gap-2 sm:w-72">
          <Label htmlFor="clients-search">{t('filter.search')}</Label>
          <Input
            id="clients-search"
            type="search"
            value={search}
            placeholder={t('clients.searchPlaceholder')}
            onChange={(event) => setSearch(event.target.value)}
          />
        </div>
        <StatusFilterSelect id="clients-status" value={status} onChange={setStatus} />
      </div>

      {clients.isPending ? <Skeleton className="h-48 w-full" /> : null}
      {clients.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {t(errorMessageKey(clients.error))}
        </p>
      ) : null}
      {clients.isSuccess && items.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('common.noResults')}</p>
      ) : null}
      {clients.isSuccess && items.length > 0 ? (
        <ClientTable items={items} actionsFor={actionsFor} />
      ) : null}
      {clients.isSuccess && clients.data.total > items.length ? (
        <p className="text-sm text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: clients.data.total })}
        </p>
      ) : null}

      {canManage ? (
        <>
          <CreateClientDialog open={creating} onOpenChange={setCreating} />
          <EditClientDialog client={editing} onClose={() => setEditing(null)} />
        </>
      ) : null}
    </div>
  );
}
