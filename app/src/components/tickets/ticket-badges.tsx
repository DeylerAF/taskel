'use client';

import { Lock } from 'lucide-react';
import { Badge } from '@/components/ui/badge';
import { useT } from '@/lib/i18n/i18n-provider';
import { STAFF_TICKET_STATUS_LABEL_KEYS } from '@/lib/labels';
import type { TicketStatus } from '@/types/api';

/** The status of a ticket in the team's words. A new ticket and one that waits for the client stand out. */
export function StaffStatusBadge({ status }: { status: TicketStatus }) {
  const t = useT();
  const standsOut = status === 'new' || status === 'waiting_client';

  return (
    <Badge variant={standsOut ? 'default' : 'outline'}>
      {t(STAFF_TICKET_STATUS_LABEL_KEYS[status])}
    </Badge>
  );
}

/**
 * What kind of message a row of the thread is, written out in words: a reply the client reads, a note only the team reads,
 * a draft nobody but the team reads until it is sent, or a message the client wrote.
 */
export type MessageKind = 'client' | 'reply' | 'internal' | 'draft';

export function MessageKindBadge({ kind }: { kind: MessageKind }) {
  const t = useT();

  if (kind === 'internal') {
    return (
      <Badge variant="outline" className="border-dashed">
        <Lock aria-hidden="true" />
        {t('tickets.kind.internal')}
      </Badge>
    );
  }
  if (kind === 'draft') {
    return <Badge variant="default">{t('tickets.kind.draft')}</Badge>;
  }
  return (
    <Badge variant={kind === 'reply' ? 'secondary' : 'outline'}>
      {kind === 'reply' ? t('tickets.kind.reply') : t('tickets.kind.client')}
    </Badge>
  );
}
