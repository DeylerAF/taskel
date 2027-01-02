'use client';

import { toast } from 'sonner';
import { ConfirmAction } from '@/components/common/confirm-action';
import { Button } from '@/components/ui/button';
import { useAuthorizeRelease } from '@/hooks/use-tickets';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { useCan } from '@/lib/auth/auth-provider';
import { type MessageKey, useT } from '@/lib/i18n/i18n-provider';
import type { SolutionDto } from '@/types/api';

/** What comes next for the version that the client accepted (docs/solutions.md). Whoever may authorize its release does it here. */
export function ReleaseLine({ ticketKey, solution }: { ticketKey: string; solution: SolutionDto }) {
  const t = useT();
  const can = useCan();
  const authorize = useAuthorizeRelease();
  const waiting = solution.release === 'waiting';
  const next: MessageKey = waiting
    ? 'solutions.releaseWaiting'
    : solution.release === 'never'
      ? 'solutions.releaseNever'
      : 'solutions.staffAccepted';

  return (
    <>
      <p className="text-sm">{t(next)}</p>
      {solution.authorized_by_name ? (
        <p className="text-sm text-muted-foreground">
          {t('solutions.releaseAuthorizedBy', { name: solution.authorized_by_name })}
        </p>
      ) : null}
      {waiting && can('releases_authorize') ? (
        <div>
          <ConfirmAction
            trigger={
              <Button size="sm" disabled={authorize.isPending}>
                {t('solutions.authorize')}
              </Button>
            }
            title={t('solutions.authorizeTitle', { version: solution.version })}
            description={t('solutions.authorizeDescription')}
            confirmLabel={t('solutions.authorize')}
            confirmVariant="default"
            onConfirm={() =>
              authorize.mutate(
                { key: ticketKey, id: solution.message_id },
                {
                  onSuccess: () => toast.success(t('solutions.authorized')),
                  onError: (error) =>
                    toast.error(
                      t(
                        error instanceof ApiError && error.code === 'conflict'
                          ? 'solutions.authorizeStale'
                          : errorMessageKey(error),
                      ),
                    ),
                },
              )
            }
          />
        </div>
      ) : null}
    </>
  );
}
