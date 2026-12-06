'use client';

import { Suspense } from 'react';
import { useSearchParams } from 'next/navigation';
import { LoadingState } from '@/components/auth/session-states';
import { ClientDetail, ClientNotFound } from '@/components/clients/client-detail';

/** A client identifier as the server creates it (a UUID). Any other value is not a client. */
const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function ClientView() {
  const id = useSearchParams().get('id') ?? '';
  if (!UUID_PATTERN.test(id)) {
    return <ClientNotFound />;
  }
  return <ClientDetail key={id} clientId={id} />;
}

/** `/clients/view/?id=…`: one client with its users (docs/SPEC.md section 1: detail pages use search params). */
export default function ClientViewPage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <ClientView />
    </Suspense>
  );
}
