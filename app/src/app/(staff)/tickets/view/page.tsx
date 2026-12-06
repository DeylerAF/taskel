'use client';

import { Suspense } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { StaffTicketPage } from '@/components/tickets/staff-ticket-page';

/** `/tickets/view/?id=TK-1001`: one ticket for staff, its thread, its drafts and its side panel. */
export default function StaffTicketViewPage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <StaffTicketPage />
    </Suspense>
  );
}
