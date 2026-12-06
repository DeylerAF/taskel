'use client';

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { ConfirmAction } from '@/components/common/confirm-action';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Skeleton } from '@/components/ui/skeleton';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { listSessions, revokeSession } from '@/lib/api/auth';
import { errorMessageKey } from '@/lib/api/errors';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { VIA_LABEL_KEYS } from '@/lib/labels';

/**
 * The open sessions of the caller. The session that made the request is marked and cannot be revoked here: signing
 * out does that. Revoking another session asks first.
 */
export function SessionsPanel() {
  const t = useT();
  const { locale } = useI18n();
  const user = useCurrentUser();
  const queryClient = useQueryClient();

  const sessions = useQuery({ queryKey: ['sessions'], queryFn: listSessions });

  const revoke = useMutation({
    mutationFn: (id: string) => revokeSession(id),
    onSuccess: () => {
      toast.success(t('sessions.revoked'));
      void queryClient.invalidateQueries({ queryKey: ['sessions'] });
    },
    onError: (error) => toast.error(t(errorMessageKey(error))),
  });

  const items = sessions.data?.items ?? [];

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('sessions.title')}</CardTitle>
        <CardDescription>{t('sessions.description')}</CardDescription>
      </CardHeader>
      <CardContent>
        {sessions.isPending ? <Skeleton className="h-24 w-full" /> : null}
        {sessions.isError ? (
          <p role="alert" className="text-sm text-destructive">
            {t(errorMessageKey(sessions.error))}
          </p>
        ) : null}
        {sessions.isSuccess && items.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('sessions.empty')}</p>
        ) : null}
        {sessions.isSuccess && items.length > 0 ? (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{t('sessions.device')}</TableHead>
                <TableHead>{t('sessions.createdAt')}</TableHead>
                <TableHead>{t('sessions.lastSeen')}</TableHead>
                <TableHead>{t('sessions.expires')}</TableHead>
                <TableHead>
                  <span className="sr-only">{t('common.actions')}</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {items.map((session) => {
                const revoking = revoke.isPending && revoke.variables === session.id;
                return (
                  <TableRow key={session.id}>
                    <TableCell>
                      {/* The inner block sets the width: a table cell ignores max-width, and the long agent text must
                          not push the actions out of the card. */}
                      <div className="flex max-w-56 flex-col gap-1">
                        <span className="font-medium">{t(VIA_LABEL_KEYS[session.via])}</span>
                        <span
                          className="truncate text-xs text-muted-foreground"
                          title={session.user_agent ?? undefined}
                        >
                          {session.user_agent ?? t('common.unknown')}
                        </span>
                        {session.current ? (
                          <Badge variant="secondary" className="w-fit">
                            {t('sessions.thisDevice')}
                          </Badge>
                        ) : null}
                      </div>
                    </TableCell>
                    <TableCell>
                      {formatDateTime(session.created_at, locale, user.timezone)}
                    </TableCell>
                    <TableCell>
                      {formatDateTime(session.last_seen_at, locale, user.timezone)}
                    </TableCell>
                    <TableCell>
                      {formatDateTime(session.expires_at, locale, user.timezone)}
                    </TableCell>
                    <TableCell className="text-right">
                      {session.current ? null : (
                        <ConfirmAction
                          trigger={
                            <Button variant="outline" size="sm" disabled={revoking}>
                              {revoking ? t('common.saving') : t('common.revoke')}
                            </Button>
                          }
                          title={t('sessions.revokeTitle')}
                          description={t('sessions.revokeDescription')}
                          confirmLabel={t('common.revoke')}
                          onConfirm={() => revoke.mutate(session.id)}
                        />
                      )}
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        ) : null}
      </CardContent>
    </Card>
  );
}
