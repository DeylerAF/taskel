'use client';

import { useSearchParams } from 'next/navigation';
import { StaffTicketFrame, StaffTicketView } from '@/components/tickets/staff-ticket-view';
import { useT } from '@/lib/i18n/i18n-provider';
import { normalizeTicketKey } from '@/lib/tickets';

/**
 * `/tickets/view/?id=TK-1001`: one ticket for staff. A value that is not a ticket key gets the same answer as a ticket that does
 * not exist. Renders inside a `<Suspense>` boundary (static export).
 */
export function StaffTicketPage() {
  const t = useT();
  const key = normalizeTicketKey(useSearchParams().get('id'));

  if (key === null) {
    return (
      <StaffTicketFrame>
        <p role="alert" className="text-sm text-destructive">
          {t('tickets.notFound')}
        </p>
      </StaffTicketFrame>
    );
  }
  return <StaffTicketView key={key} ticketKey={key} />;
}
