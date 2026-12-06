'use client';

import { useSearchParams } from 'next/navigation';
import { TicketView } from '@/components/portal/ticket-view';
import { useT } from '@/lib/i18n/i18n-provider';
import { normalizeTicketKey } from '@/lib/tickets';

/**
 * `/portal/tickets/view/?id=TK-1001`: one ticket of the caller's client. A key that is not a ticket key gets the same answer
 * as a ticket that does not exist. Renders inside a `<Suspense>` boundary (static export).
 */
export function TicketPage() {
  const t = useT();
  const key = normalizeTicketKey(useSearchParams().get('id'));

  if (key === null) {
    return (
      <p role="alert" className="text-sm text-destructive">
        {t('portal.ticketNotFound')}
      </p>
    );
  }
  return <TicketView key={key} ticketKey={key} />;
}
