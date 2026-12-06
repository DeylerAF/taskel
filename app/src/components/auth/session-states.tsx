'use client';

import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Skeleton } from '@/components/ui/skeleton';
import { useT } from '@/lib/i18n/i18n-provider';

/** Placeholder while the session is being checked. */
export function LoadingState() {
  const t = useT();

  return (
    <div role="status" aria-live="polite" className="flex flex-col gap-3 py-10">
      <Skeleton className="h-6 w-48" />
      <Skeleton className="h-4 w-72 max-w-full" />
      <span className="sr-only">{t('common.loading')}</span>
    </div>
  );
}

/**
 * The page of an address that the signed-in person may not open (a member at an administrator's page, for example). The
 * address stays as it is: nothing redirects, so the person sees what was refused.
 */
export function ForbiddenState() {
  const t = useT();

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('errors.forbiddenTitle')}</CardTitle>
        <CardDescription>{t('errors.forbidden')}</CardDescription>
      </CardHeader>
    </Card>
  );
}

/**
 * Shown when a session exists but the server did not answer. The session is kept, so the person can retry
 * instead of signing in again.
 */
export function ServerUnreachable({ onRetry }: { onRetry: () => void }) {
  const t = useT();

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('errors.unreachableTitle')}</CardTitle>
        <CardDescription>{t('errors.unreachable')}</CardDescription>
      </CardHeader>
      <CardContent>
        <Button onClick={onRetry}>{t('common.retry')}</Button>
      </CardContent>
    </Card>
  );
}
