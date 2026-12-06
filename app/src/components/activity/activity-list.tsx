'use client';

import Link from 'next/link';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { ViaBadge } from '@/components/activity/via-badge';
import { useTaskSheet } from '@/hooks/use-task-sheet';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime, formatDuration } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { ACTIVITY_ACTION_LABEL_KEYS, ENTITY_TYPE_LABEL_KEYS } from '@/lib/labels';
import { staffTicketHref } from '@/lib/tickets';
import type { ActivityDto } from '@/types/api';

/**
 * Rows of the activity log, one line each. `showObject` adds the object of the row: a task key opens its side sheet, and a
 * ticket key opens the ticket. The task detail shows its rows without the object column, because they are all about that task.
 */
export function ActivityList({
  items,
  showObject = false,
}: {
  items: ActivityDto[];
  showObject?: boolean;
}) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const sheet = useTaskSheet();

  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{t('activity.when')}</TableHead>
          <TableHead>{t('activity.who')}</TableHead>
          <TableHead>{t('activity.channel')}</TableHead>
          <TableHead>{t('activity.what')}</TableHead>
          {showObject ? <TableHead>{t('activity.object')}</TableHead> : null}
        </TableRow>
      </TableHeader>
      <TableBody>
        {items.map((row) => {
          const actionKey = ACTIVITY_ACTION_LABEL_KEYS[row.action];
          const entityKey = ENTITY_TYPE_LABEL_KEYS[row.entity_type];
          const key = typeof row.data.key === 'string' ? row.data.key : null;
          const minutes = typeof row.data.minutes === 'number' ? row.data.minutes : null;
          const who =
            row.actor_name ?? (row.via === 'system' ? t('via.system') : t('common.unknown'));
          return (
            <TableRow key={row.id}>
              <TableCell className="whitespace-nowrap">
                {formatDateTime(row.at, locale, viewer.timezone)}
              </TableCell>
              <TableCell>
                <span className="block max-w-44 truncate" title={who}>
                  {who}
                </span>
              </TableCell>
              <TableCell>
                <ViaBadge via={row.via} clientLabel={row.client_label} />
              </TableCell>
              <TableCell>
                <span className="block max-w-72 truncate">
                  {actionKey ? t(actionKey) : row.action}
                  {minutes !== null ? ` · ${formatDuration(minutes, t)}` : ''}
                </span>
              </TableCell>
              {showObject ? (
                <TableCell className="whitespace-nowrap">
                  {key ? (
                    <Link
                      href={
                        row.entity_type === 'ticket' ? staffTicketHref(key) : sheet.hrefFor(key)
                      }
                      className="font-mono text-xs font-medium underline-offset-4 hover:underline"
                    >
                      {key}
                    </Link>
                  ) : (
                    <span className="text-muted-foreground">
                      {entityKey ? t(entityKey) : row.entity_type}
                    </span>
                  )}
                </TableCell>
              ) : null}
            </TableRow>
          );
        })}
      </TableBody>
    </Table>
  );
}
