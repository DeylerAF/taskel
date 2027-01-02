'use client';

import { ForbiddenState } from '@/components/auth/session-states';
import { StaffNewTicket } from '@/components/tickets/staff-new-ticket';
import { useCan } from '@/lib/auth/auth-provider';

/** `/tickets/new/`: a new ticket made by staff for a client. */
export default function NewStaffTicketPage() {
  return useCan()('tickets_work') ? <StaffNewTicket /> : <ForbiddenState />;
}
