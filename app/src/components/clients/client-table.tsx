'use client';

import Link from 'next/link';
import { RowActionsMenu, type RowActions } from '@/components/common/row-actions';
import { Badge } from '@/components/ui/badge';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import type { ClientDto } from '@/types/api';

/** The address of the detail page of a client (`/clients/view/?id=…`). */
export function clientDetailHref(id: string): string {
  return `/clients/view/?id=${encodeURIComponent(id)}`;
}

interface ClientTableProps {
  items: ClientDto[];
  /** The actions of each row. Without this function the table has no actions column (read-only views). */
  actionsFor?: (client: ClientDto) => RowActions;
}

/** Client organisations in a table. The name opens the detail page. */
export function ClientTable({ items, actionsFor }: ClientTableProps) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();

  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{t('common.name')}</TableHead>
          <TableHead>{t('clients.slug')}</TableHead>
          <TableHead>{t('common.status')}</TableHead>
          <TableHead>{t('clients.columnAi')}</TableHead>
          <TableHead>{t('clients.columnUsers')}</TableHead>
          <TableHead>{t('common.created')}</TableHead>
          {actionsFor ? (
            <TableHead>
              <span className="sr-only">{t('common.actions')}</span>
            </TableHead>
          ) : null}
        </TableRow>
      </TableHeader>
      <TableBody>
        {items.map((client) => (
          <TableRow key={client.id}>
            <TableCell className="font-medium">
              <Link
                href={clientDetailHref(client.id)}
                className="underline-offset-4 hover:underline"
              >
                {client.name}
              </Link>
            </TableCell>
            <TableCell className="font-mono text-xs">{client.slug}</TableCell>
            <TableCell>
              <Badge variant={client.is_active ? 'secondary' : 'outline'}>
                {t(client.is_active ? 'common.active' : 'common.inactive')}
              </Badge>
            </TableCell>
            <TableCell>
              <Badge variant={client.ai_enabled ? 'secondary' : 'outline'}>
                {t(client.ai_enabled ? 'clients.aiAllowed' : 'clients.aiNotAllowed')}
              </Badge>
            </TableCell>
            <TableCell>{client.user_count}</TableCell>
            <TableCell className="whitespace-nowrap">
              {formatDateTime(client.created_at, locale, viewer.timezone)}
            </TableCell>
            {actionsFor ? (
              <TableCell>
                <RowActionsMenu
                  actions={actionsFor(client)}
                  name={client.name}
                  deactivateTitle={t('clients.deactivateTitle')}
                  deactivateDescription={t('clients.deactivateDescription')}
                />
              </TableCell>
            ) : null}
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}
