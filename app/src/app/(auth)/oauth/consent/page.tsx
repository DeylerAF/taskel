'use client';

import { useSearchParams } from 'next/navigation';
import { Suspense } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { ConsentScreen } from '@/components/oauth/consent-screen';
import { requestIdOf } from '@/lib/oauth/consent';

/** The request named by the address, read on the client (the export has no server to read it). */
function ConsentAtAddress() {
  const requestId = requestIdOf(useSearchParams().get('request'));
  return <ConsentScreen requestId={requestId} />;
}

/**
 * `/oauth/consent/?request=<id>`: the page where a staff member approves or denies a connection that Claude asks for (milestone
 * M5-C). It works signed out: the person signs in and the sign-in page returns them to this request.
 */
export default function ConsentPage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <ConsentAtAddress />
    </Suspense>
  );
}
