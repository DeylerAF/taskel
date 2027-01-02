'use client';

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
import { KIND_LABEL_KEYS, ROLE_LABEL_KEYS } from '@/lib/labels';
import { accessText } from '@/lib/permissions';
import type { UserDto } from '@/types/api';

interface UserTableProps {
  items: UserDto[];
  /** Staff lists name the client of each account. The list of one client does not need it. */
  showClient: boolean;
  /** The actions of each row. Without this function the table has no actions column (read-only views). */
  actionsFor?: (user: UserDto) => RowActions;
}

/**
 * Accounts in a table, one line to a row (docs/milestones/M2-work-and-mcp.md, Carried over from M1). A long name, address,
 * client or role is cut short with its full value in a tooltip, and the actions sit in one "more" menu.
 */
export function UserTable({ items, showClient, actionsFor }: UserTableProps) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();

  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{t('users.nameAndEmail')}</TableHead>
          <TableHead>{t('users.typeAndRole')}</TableHead>
          <TableHead>{t('common.status')}</TableHead>
          <TableHead>{t('users.lastSignIn')}</TableHead>
          {actionsFor ? (
            <TableHead>
              <span className="sr-only">{t('common.actions')}</span>
            </TableHead>
          ) : null}
        </TableRow>
      </TableHeader>
      <TableBody>
        {items.map((user) => {
          // The first part is the client of the account (or its kind, on staff lists without a client), then the role. Whoever
          // manages the team reads the profile of each person instead.
          const role = user.access ? accessText(user.access, t) : t(ROLE_LABEL_KEYS[user.role]);
          const who = showClient ? (user.client_name ?? t(KIND_LABEL_KEYS[user.kind])) : null;
          const typeAndRole = who ? `${who} · ${role}` : role;
          return (
            <TableRow key={user.id}>
              <TableCell>
                <div className="flex min-w-0 items-baseline gap-2">
                  <span className="max-w-36 shrink-0 truncate font-medium" title={user.name}>
                    {user.name}
                  </span>
                  <span
                    className="min-w-0 max-w-52 truncate text-xs text-muted-foreground"
                    title={user.email}
                  >
                    {user.email}
                  </span>
                </div>
              </TableCell>
              <TableCell>
                <span className="block max-w-56 truncate" title={typeAndRole}>
                  {typeAndRole}
                </span>
              </TableCell>
              <TableCell>
                <div className="flex flex-nowrap gap-1">
                  <Badge variant={user.is_active ? 'secondary' : 'outline'}>
                    {t(user.is_active ? 'common.active' : 'common.inactive')}
                  </Badge>
                  {user.is_active && !user.has_password ? (
                    <Badge variant="outline" className="whitespace-nowrap">
                      {t('users.pendingActivation')}
                    </Badge>
                  ) : null}
                </div>
              </TableCell>
              <TableCell className="whitespace-nowrap">
                {user.last_login_at
                  ? formatDateTime(user.last_login_at, locale, viewer.timezone)
                  : t('common.never')}
              </TableCell>
              {actionsFor ? (
                <TableCell>
                  <RowActionsMenu
                    actions={actionsFor(user)}
                    name={user.name}
                    deactivateTitle={t('users.deactivateTitle')}
                    deactivateDescription={t('users.deactivateDescription')}
                  />
                </TableCell>
              ) : null}
            </TableRow>
          );
        })}
      </TableBody>
    </Table>
  );
}
