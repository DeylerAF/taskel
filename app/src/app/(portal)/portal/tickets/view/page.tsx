'use client';

import { Suspense } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { TicketPage } from '@/components/portal/ticket-page';

/** `/portal/tickets/view/?id=TK-1001`: one ticket, its thread and its reply box. */
export default function PortalTicketViewPage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <TicketPage />
    </Suspense>
  );
}
