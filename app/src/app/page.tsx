'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { LoadingState, ServerUnreachable } from '@/components/auth/session-states';
import { useAuth } from '@/lib/auth/auth-provider';
import { homePathFor } from '@/lib/auth/home';

/**
 * `/` sends the person to the sign-in page when there is no session, and to their home when there is one. A
 * session that cannot be checked because the server is down stays as it is, and the page offers a retry.
 */
export default function RootPage() {
  const router = useRouter();
  const { status, user, retry } = useAuth();
  const kind = user?.kind;

  useEffect(() => {
    if (status === 'anonymous') {
      router.replace('/login/');
    } else if (status === 'authenticated' && kind) {
      router.replace(homePathFor(kind));
    }
  }, [status, kind, router]);

  return (
    <div className="mx-auto flex w-full max-w-md flex-col px-4 py-12">
      {status === 'unreachable' ? <ServerUnreachable onRetry={retry} /> : <LoadingState />}
    </div>
  );
}
