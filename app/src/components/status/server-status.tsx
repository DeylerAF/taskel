'use client';

import { useQuery } from '@tanstack/react-query';
import { Badge } from '@/components/ui/badge';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Skeleton } from '@/components/ui/skeleton';
import { getHealth } from '@/lib/api/health';
import { getMeta } from '@/lib/api/meta';
import { useServerUrl } from '@/lib/api/server-url';
import { type MessageKey, useI18n } from '@/lib/i18n/i18n-provider';

type ServerState = 'checking' | 'online' | 'databaseDown' | 'unreachable';

const POLL_INTERVAL_MS = 10_000;

const STATE_BADGE: Record<
  ServerState,
  { label: MessageKey; variant: 'default' | 'secondary' | 'destructive' | 'outline' }
> = {
  checking: { label: 'status.checking', variant: 'outline' },
  online: { label: 'status.online', variant: 'default' },
  databaseDown: { label: 'status.databaseDown', variant: 'secondary' },
  unreachable: { label: 'status.unreachable', variant: 'destructive' },
};

/**
 * Live server status. `/healthz` gives reachability and the database state (polled every 10 seconds); the version
 * comes from `GET /api/v1/meta`, typed by the generated `MetaDto`. Both queries are keyed by the server address, so
 * saving another address in the desktop app fetches again. Without `alwaysVisible` the card shows only while the server
 * is unreachable or its database is down (the sign-in page of the web app, docs/milestones/M2-work-and-mcp.md).
 */
export function ServerStatus({ alwaysVisible = true }: { alwaysVisible?: boolean }) {
  const { locale, t } = useI18n();
  const serverUrl = useServerUrl();
  const enabled = serverUrl !== '';

  const health = useQuery({
    queryKey: ['health', serverUrl],
    queryFn: getHealth,
    enabled,
    retry: false,
    refetchInterval: POLL_INTERVAL_MS,
  });

  const meta = useQuery({
    queryKey: ['meta', serverUrl],
    queryFn: getMeta,
    enabled,
    retry: false,
  });

  let state: ServerState = 'checking';
  if (health.isError) {
    state = 'unreachable';
  } else if (health.data) {
    state = health.data.db ? 'online' : 'databaseDown';
  }
  const badge = STATE_BADGE[state];
  const problem = state === 'unreachable' || state === 'databaseDown';
  if (!alwaysVisible && !problem) {
    return null;
  }

  const checkedAt = health.dataUpdatedAt || health.errorUpdatedAt;
  const checkedTime =
    checkedAt > 0
      ? new Intl.DateTimeFormat(locale, {
          hour: '2-digit',
          minute: '2-digit',
          second: '2-digit',
        }).format(checkedAt)
      : null;

  let databaseText = '-';
  if (state === 'online') {
    databaseText = t('status.databaseOk');
  } else if (state === 'databaseDown') {
    databaseText = t('status.databaseUnavailable');
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('status.title')}</CardTitle>
        <CardDescription>{t('status.description')}</CardDescription>
      </CardHeader>
      <CardContent className="space-y-6">
        <div className="flex flex-wrap items-center gap-3" aria-live="polite">
          <Badge variant={badge.variant}>{t(badge.label)}</Badge>
          {state === 'checking' ? (
            <Skeleton className="h-4 w-24" />
          ) : meta.data ? (
            <span className="text-sm text-muted-foreground">
              {t('status.version', { version: meta.data.version })}
            </span>
          ) : null}
        </div>

        <dl className="grid gap-4 text-sm sm:grid-cols-2">
          <div className="space-y-1">
            <dt className="text-muted-foreground">{t('status.server')}</dt>
            <dd className="font-mono break-all">{serverUrl || '-'}</dd>
          </div>
          <div className="space-y-1">
            <dt className="text-muted-foreground">{t('status.database')}</dt>
            <dd>{databaseText}</dd>
          </div>
        </dl>

        {state === 'unreachable' ? (
          <p role="alert" className="text-sm text-muted-foreground">
            {t('status.unreachableHint', { url: serverUrl || '-' })}
          </p>
        ) : null}

        {checkedTime ? (
          <p className="text-xs text-muted-foreground">
            {t('status.lastChecked', { time: checkedTime })}
          </p>
        ) : null}
      </CardContent>
    </Card>
  );
}
