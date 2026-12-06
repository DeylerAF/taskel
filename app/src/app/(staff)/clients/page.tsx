'use client';

import { ClientsPanel } from '@/components/clients/clients-panel';

/** `/clients/`: the client organisations. Members read the list; administrators change it. */
export default function ClientsPage() {
  return <ClientsPanel />;
}
