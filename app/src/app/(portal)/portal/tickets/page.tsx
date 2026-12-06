'use client';

import { Suspense } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { PortalTicketsPanel } from '@/components/portal/portal-tickets-panel';

/** `/portal/tickets/`: the tickets of the client, with filters and unread marks. */
export default function PortalTicketsPage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <PortalTicketsPanel />
    </Suspense>
  );
}
