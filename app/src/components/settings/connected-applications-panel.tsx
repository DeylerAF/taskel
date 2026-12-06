'use client';

import { useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { ConfirmAction } from '@/components/common/confirm-action';
import { STACKED_CELL_CLASS } from '@/components/common/stacked-cell';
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
import { useConnectedApplications } from '@/hooks/use-oauth';
import { errorMessageKey } from '@/lib/api/errors';
import { disconnectApplication } from '@/lib/api/oauth';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { MAX_CONNECTED_APPLICATIONS, accessSentenceKeys } from '@/lib/oauth/grants';

/**
 * The applications connected to the caller's account (milestone M5-C, docs/milestones/M5-oauth.md, App): the host of each one is
 * the fact to go by, its name is what it said of itself, and disconnecting one asks first. The page shows the limit of live
 * connections, so a person who reaches it knows where to make room.
 */
export function ConnectedApplicationsPanel() {
  const t = useT();
  const { locale } = useI18n();
  const user = useCurrentUser();
  const queryClient = useQueryClient();
  const applications = useConnectedApplications();

  const disconnect = useMutation({
    mutationFn: (id: string) => disconnectApplication(id),
    onSuccess: () => {
      toast.success(t('applications.disconnected'));
      void queryClient.invalidateQueries({ queryKey: ['oauth', 'grants'] });
    },
    onError: (error) => toast.error(t(errorMessageKey(error))),
  });

  const items = applications.data?.items ?? [];

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('applications.title')}</CardTitle>
        <CardDescription>{t('applications.description')}</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        <p className="text-xs text-muted-foreground">
          {t('oauth.maxApplications', { count: MAX_CONNECTED_APPLICATIONS })}
        </p>
        {applications.isPending ? <Skeleton className="h-24 w-full" /> : null}
        {applications.isError ? (
          <p role="alert" className="text-sm text-destructive">
            {t(errorMessageKey(applications.error))}
          </p>
        ) : null}
        {applications.isSuccess && items.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('applications.empty')}</p>
        ) : null}
        {applications.isSuccess && items.length > 0 ? (
          // Below the medium width each application is a stack of its cells, each named by its column, so the actions stay inside the
          // card on a phone (milestone M5-D; the same pattern as the administration's connections, M5-0A item 15).
          <Table className="block md:table">
            <TableHeader className="hidden md:table-header-group">
              <TableRow>
                <TableHead>{t('applications.colApplication')}</TableHead>
                <TableHead>{t('applications.colAccess')}</TableHead>
                <TableHead>{t('applications.colActivity')}</TableHead>
                <TableHead>
                  <span className="sr-only">{t('common.actions')}</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody className="block md:table-row-group">
              {items.map((application) => {
                const disconnecting =
                  disconnect.isPending && disconnect.variables === application.id;
                return (
                  <TableRow
                    key={application.id}
                    className="flex flex-col gap-3 py-4 md:table-row md:py-0"
                  >
                    <TableCell
                      data-label={t('applications.colApplication')}
                      className={STACKED_CELL_CLASS}
                    >
                      {/* The inner block sets the width: a table cell ignores max-width, and a long host or name must not push
                          the actions out of the card. */}
                      <div className="flex min-w-0 flex-col gap-1 md:max-w-56">
                        <span className="font-medium break-all">{application.client_host}</span>
                        <span className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                          <span className="break-all">
                            {application.client_name ?? t('applications.noName')}
                          </span>
                          <Badge variant="outline">{t('oauth.unverified')}</Badge>
                        </span>
                      </div>
                    </TableCell>
                    <TableCell
                      data-label={t('applications.colAccess')}
                      className={STACKED_CELL_CLASS}
                    >
                      <ul className="list-disc pl-5 text-sm">
                        {accessSentenceKeys(application.scopes).map((key) => (
                          <li key={key}>{t(key)}</li>
                        ))}
                      </ul>
                    </TableCell>
                    <TableCell
                      data-label={t('applications.colActivity')}
                      className={STACKED_CELL_CLASS}
                    >
                      <div className="flex flex-col gap-1 text-xs text-muted-foreground">
                        {application.connected ? null : (
                          <span className="font-medium text-foreground">
                            {t('applications.needsApproval')}
                          </span>
                        )}
                        <span>
                          {t('applications.connectedOn', {
                            date: formatDateTime(application.created_at, locale, user.timezone),
                          })}
                        </span>
                        <span>
                          {application.last_used_at === null
                            ? t('applications.neverUsed')
                            : t('applications.lastUsed', {
                                date: formatDateTime(
                                  application.last_used_at,
                                  locale,
                                  user.timezone,
                                ),
                              })}
                        </span>
                        <span>
                          {t('applications.expires', {
                            date: formatDateTime(application.expires_at, locale, user.timezone),
                          })}
                        </span>
                      </div>
                    </TableCell>
                    <TableCell className={`${STACKED_CELL_CLASS} md:text-right`}>
                      <ConfirmAction
                        trigger={
                          <Button variant="outline" size="sm" disabled={disconnecting}>
                            {disconnecting
                              ? t('applications.disconnecting')
                              : t('applications.disconnect')}
                          </Button>
                        }
                        title={t('applications.disconnectTitle')}
                        description={t('applications.disconnectDescription')}
                        confirmLabel={t('applications.disconnect')}
                        onConfirm={() => disconnect.mutate(application.id)}
                      />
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
