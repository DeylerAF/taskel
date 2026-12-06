'use client';

import { Plus } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { ConfirmAction } from '@/components/common/confirm-action';
import { STACKED_CELL_CLASS } from '@/components/common/stacked-cell';
import {
  AddConnectionDialog,
  ReplaceKeyDialog,
} from '@/components/administration/connection-dialogs';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card';
import { Skeleton } from '@/components/ui/skeleton';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import {
  useModelConnections,
  useRemoveModelConnection,
  useTestModelConnection,
} from '@/hooks/use-model-connections';
import { PROVIDER_LABEL_KEYS, TEST_RESULT_LABEL_KEYS } from '@/lib/ai-models';
import { errorMessageKey, errorMessageKeyWith } from '@/lib/api/errors';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import { countKey, useI18n, useT } from '@/lib/i18n/i18n-provider';
import type { ModelConnectionDto, ModelOption } from '@/types/api';

interface ConnectionsCardProps {
  /** Receives the models a test listed for a connection (none when the key was refused). */
  onTested: (connectionId: string, models: ModelOption[]) => void;
}

/** Every key is shown as this many dots and then its last four characters: the full key is never part of an answer. */
const KEY_DOTS = '••••••••';

/**
 * The model connections of the administration panel: the provider, the name, the key as dots and its last four characters,
 * the last test, and the actions of each row (replace the key, remove the connection).
 */
export function ConnectionsCard({ onTested }: ConnectionsCardProps) {
  const t = useT();
  const { locale } = useI18n();
  const connections = useModelConnections();
  const remove = useRemoveModelConnection();
  const test = useTestModelConnection();
  const [adding, setAdding] = useState(false);
  const [replacing, setReplacing] = useState<ModelConnectionDto | null>(null);
  const items = connections.data?.items ?? [];

  function removeConnection(connection: ModelConnectionDto) {
    remove.mutate(connection.id, {
      onSuccess: () => toast.success(t('aiModels.connections.removed')),
      onError: (error) =>
        toast.error(
          t(errorMessageKeyWith(error, { conflict: 'aiModels.connections.inUseConflict' })),
        ),
    });
  }

  function testConnection(connection: ModelConnectionDto) {
    test.mutate(connection.id, {
      onSuccess: (result) => {
        const models = result.models ?? [];
        onTested(connection.id, models);
        if (result.result === 'ok') {
          toast.success(
            t(countKey('aiModels.connections.testOk', models.length, locale), {
              count: models.length,
            }),
          );
        } else {
          toast.error(t(TEST_RESULT_LABEL_KEYS[result.result]));
        }
      },
      onError: (error) => {
        onTested(connection.id, []);
        toast.error(t(errorMessageKey(error)));
      },
    });
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('aiModels.connections.title')}</CardTitle>
        <CardDescription>{t('aiModels.connections.description')}</CardDescription>
        <CardAction>
          <Button onClick={() => setAdding(true)}>
            <Plus aria-hidden="true" />
            {t('aiModels.connections.add')}
          </Button>
        </CardAction>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        <p className="text-sm text-muted-foreground">{t('aiModels.connections.keptEncrypted')}</p>
        {connections.isPending ? <Skeleton className="h-24 w-full" /> : null}
        {connections.isError ? (
          <p role="alert" className="text-sm text-destructive">
            {t(errorMessageKey(connections.error))}
          </p>
        ) : null}
        {connections.isSuccess && items.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('aiModels.connections.empty')}</p>
        ) : null}
        {connections.isSuccess && items.length > 0 ? (
          <ConnectionTable
            items={items}
            removing={remove.isPending}
            testingId={test.isPending ? test.variables : undefined}
            onTest={testConnection}
            onReplace={setReplacing}
            onRemove={removeConnection}
          />
        ) : null}
      </CardContent>
      <AddConnectionDialog open={adding} onOpenChange={setAdding} />
      <ReplaceKeyDialog connection={replacing} onClose={() => setReplacing(null)} />
    </Card>
  );
}

interface ConnectionTableProps {
  items: ModelConnectionDto[];
  removing: boolean;
  /** The connection whose test is running, while one is. */
  testingId: string | undefined;
  onTest: (connection: ModelConnectionDto) => void;
  onReplace: (connection: ModelConnectionDto) => void;
  onRemove: (connection: ModelConnectionDto) => void;
}

function ConnectionTable({
  items,
  removing,
  testingId,
  onTest,
  onReplace,
  onRemove,
}: ConnectionTableProps) {
  const t = useT();
  const { locale } = useI18n();
  const user = useCurrentUser();
  const when = (value: string | null) => formatDateTime(value, locale, user.timezone);

  return (
    // Below the medium width each connection is a stack of its cells, each named by its column (milestone M5-0A, item 15); from the
    // medium width on it is the table.
    <Table className="block md:table">
      <TableHeader className="hidden md:table-header-group">
        <TableRow>
          <TableHead>{t('aiModels.connections.colConnection')}</TableHead>
          <TableHead>{t('aiModels.connections.colKey')}</TableHead>
          <TableHead>{t('aiModels.connections.colTest')}</TableHead>
          <TableHead>
            <span className="sr-only">{t('common.actions')}</span>
          </TableHead>
        </TableRow>
      </TableHeader>
      <TableBody className="block md:table-row-group">
        {items.map((connection) => (
          <TableRow key={connection.id} className="flex flex-col gap-3 py-4 md:table-row md:py-0">
            <TableCell
              data-label={t('aiModels.connections.colConnection')}
              className={STACKED_CELL_CLASS}
            >
              <div className="flex min-w-0 flex-col gap-1">
                <span className="font-medium break-words">{connection.label}</span>
                <span className="text-sm text-muted-foreground">
                  {t(PROVIDER_LABEL_KEYS[connection.provider])}
                </span>
                {connection.base_url ? (
                  <span className="font-mono text-xs break-all text-muted-foreground">
                    {t('aiModels.connections.address', { address: connection.base_url })}
                  </span>
                ) : null}
                {connection.in_use || !connection.key_readable ? (
                  <span className="flex flex-wrap gap-2 pt-1">
                    {connection.in_use ? (
                      <Badge variant="secondary">{t('aiModels.connections.inUseBadge')}</Badge>
                    ) : null}
                    {connection.key_readable ? null : (
                      <Badge variant="destructive">
                        {t('aiModels.connections.unreadableBadge')}
                      </Badge>
                    )}
                  </span>
                ) : null}
              </div>
            </TableCell>
            <TableCell data-label={t('aiModels.connections.colKey')} className={STACKED_CELL_CLASS}>
              <div className="flex flex-col gap-1">
                <span className="font-mono text-sm">
                  {KEY_DOTS}
                  {connection.key_hint}
                </span>
                <span className="text-sm text-muted-foreground">
                  {t('aiModels.connections.keySetOn', { date: when(connection.key_set_at) })}
                </span>
                {connection.key_readable ? null : (
                  <span className="text-sm text-destructive">
                    {t('aiModels.connections.keyUnreadable')}
                  </span>
                )}
              </div>
            </TableCell>
            <TableCell
              data-label={t('aiModels.connections.colTest')}
              className={STACKED_CELL_CLASS}
            >
              {connection.last_test_result ? (
                <div className="flex flex-col gap-1">
                  <span>{t(TEST_RESULT_LABEL_KEYS[connection.last_test_result])}</span>
                  <span className="text-sm text-muted-foreground">
                    {when(connection.last_tested_at)}
                  </span>
                </div>
              ) : (
                <span className="text-muted-foreground">{t('aiModels.connections.notTested')}</span>
              )}
            </TableCell>
            <TableCell className="block p-0 md:table-cell md:p-2">
              <div className="flex flex-col items-start gap-2 md:items-end">
                <div className="flex flex-wrap justify-start gap-2 md:justify-end">
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={testingId !== undefined}
                    onClick={() => onTest(connection)}
                  >
                    {testingId === connection.id
                      ? t('aiModels.connections.testing')
                      : t('aiModels.connections.test')}
                  </Button>
                  <Button variant="outline" size="sm" onClick={() => onReplace(connection)}>
                    {t('aiModels.connections.replaceKey')}
                  </Button>
                  <ConfirmAction
                    trigger={
                      <Button variant="outline" size="sm" disabled={connection.in_use || removing}>
                        {t('aiModels.connections.remove')}
                      </Button>
                    }
                    title={t('aiModels.connections.removeTitle')}
                    description={t('aiModels.connections.removeDescription')}
                    confirmLabel={t('aiModels.connections.remove')}
                    onConfirm={() => onRemove(connection)}
                  />
                </div>
                {connection.in_use ? (
                  <p className="max-w-56 text-xs text-muted-foreground md:text-right">
                    {t('aiModels.connections.inUseHint')}
                  </p>
                ) : null}
              </div>
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}
