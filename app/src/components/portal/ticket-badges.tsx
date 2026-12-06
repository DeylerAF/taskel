'use client';

import { Badge } from '@/components/ui/badge';
import { useT } from '@/lib/i18n/i18n-provider';
import { TICKET_STATUS_LABEL_KEYS } from '@/lib/labels';
import type { TicketStatus } from '@/types/api';

/** The status of a ticket in the client's words. Waiting for the client is the one status that stands out. */
export function TicketStatusBadge({ status }: { status: TicketStatus }) {
  const t = useT();

  return (
    <Badge variant={status === 'waiting_client' ? 'default' : 'outline'}>
      {t(TICKET_STATUS_LABEL_KEYS[status])}
    </Badge>
  );
}

/** The mark of a ticket with something new for this person: a dot and a word, so it reads without colour. */
export function UnreadMark() {
  const t = useT();

  return (
    <span className="inline-flex shrink-0 items-center gap-1.5 text-xs font-medium text-primary">
      <span aria-hidden="true" className="size-2 rounded-full bg-primary" />
      {t('portal.unread')}
    </span>
  );
}
