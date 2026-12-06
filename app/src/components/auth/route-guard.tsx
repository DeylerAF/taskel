'use client';

import { useRouter } from 'next/navigation';
import { useEffect, type ReactNode } from 'react';
import { LoadingState, ServerUnreachable } from '@/components/auth/session-states';
import { useAuth } from '@/lib/auth/auth-provider';
import { homePathFor } from '@/lib/auth/home';
import type { UserKind } from '@/types/api';

/** Who may see the children: anyone signed in, or one kind of user. */
export type GuardRule = 'any' | UserKind;

/**
 * Renders its children only for a signed-in person allowed by `rule`. An anonymous visitor goes to the sign-in
 * page; a person of the other kind goes to their own home (docs/SPEC.md section 4). While the session is checked,
 * a placeholder is shown, so no protected content flashes.
 */
export function RouteGuard({ rule, children }: { rule: GuardRule; children: ReactNode }) {
  const router = useRouter();
  const { status, user, retry } = useAuth();
  const kind = user?.kind;
  const wrongKind = status === 'authenticated' && rule !== 'any' && kind !== rule;

  useEffect(() => {
    if (status === 'anonymous') {
      router.replace('/login/');
    } else if (wrongKind && kind) {
      router.replace(homePathFor(kind));
    }
  }, [status, wrongKind, kind, router]);

  if (status === 'authenticated' && !wrongKind) {
    return <>{children}</>;
  }
  if (status === 'unreachable') {
    return <ServerUnreachable onRetry={retry} />;
  }
  return <LoadingState />;
}
