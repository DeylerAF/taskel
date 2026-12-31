'use client';

import Link from 'next/link';
import { TicketStatusBadge, UnreadMark } from '@/components/portal/ticket-badges';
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
import { TICKET_KIND_LABEL_KEYS, TICKET_PRIORITY_LABEL_KEYS } from '@/lib/labels';
import { ticketHref } from '@/lib/tickets';
import { cn } from '@/lib/utils';
import type { ClientTicketDto } from '@/types/api';

/**
 * Tickets in a table, one line to a row. The key and the title open the ticket. A ticket with something new for the
 * person shows the unread mark, and its title in bold.
 */
export function TicketTable({ items }: { items: ClientTicketDto[] }) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();

  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{t('common.key')}</TableHead>
          <TableHead>{t('common.title')}</TableHead>
          <TableHead>{t('common.type')}</TableHead>
          <TableHead>{t('tasks.priorityLabel')}</TableHead>
          <TableHead>{t('common.project')}</TableHead>
          <TableHead>{t('common.status')}</TableHead>
          <TableHead>{t('portal.updated')}</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {items.map((ticket) => {
          const href = ticketHref(ticket.key);
          return (
            <TableRow key={ticket.key}>
              <TableCell className="whitespace-nowrap">
                <Link
                  href={href}
                  className="font-mono text-xs font-medium underline-offset-4 hover:underline"
                >
                  {ticket.key}
                </Link>
              </TableCell>
              <TableCell>
                <div className="flex min-w-0 items-center gap-3">
                  <Link
                    href={href}
                    title={ticket.title}
                    className={cn(
                      'block max-w-80 truncate underline-offset-4 hover:underline',
                      ticket.unread && 'font-semibold',
                    )}
                  >
                    {ticket.title}
                  </Link>
                  {ticket.unread ? <UnreadMark /> : null}
                </div>
              </TableCell>
              <TableCell className="whitespace-nowrap">
                {t(TICKET_KIND_LABEL_KEYS[ticket.kind])}
              </TableCell>
              <TableCell className="whitespace-nowrap">
                {t(TICKET_PRIORITY_LABEL_KEYS[ticket.priority])}
              </TableCell>
              <TableCell>
                <span className="block max-w-40 truncate" title={ticket.project_name ?? undefined}>
                  {ticket.project_name ?? t('portal.noProject')}
                </span>
              </TableCell>
              <TableCell>
                <TicketStatusBadge status={ticket.status} />
              </TableCell>
              <TableCell className="whitespace-nowrap">
                {formatDateTime(ticket.updated_at, locale, viewer.timezone)}
              </TableCell>
            </TableRow>
          );
        })}
      </TableBody>
    </Table>
  );
}
