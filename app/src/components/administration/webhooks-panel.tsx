'use client';

import { Copy, Plus } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { WebhookDeliveries } from '@/components/administration/webhook-deliveries';
import { WebhookForm } from '@/components/administration/webhook-form';
import { ConfirmAction } from '@/components/common/confirm-action';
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
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Skeleton } from '@/components/ui/skeleton';
import { useRemoveWebhook, useUpdateWebhook, useWebhooks } from '@/hooks/use-webhooks';
import { errorMessageKey } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { WEBHOOK_EVENT_LABEL_KEYS } from '@/lib/webhooks';
import type { CreatedWebhook, WebhookDto } from '@/types/api';

/** What the dialog of the panel shows: the form (of a new webhook when it has none), or the deliveries of one. */
type Open =
  { kind: 'form'; webhook: WebhookDto | null } | { kind: 'deliveries'; webhook: WebhookDto };

/** `/settings/administration/webhooks/`: the applications that Taskel tells about its changes (docs/webhooks.md). */
export function WebhooksPanel() {
  const t = useT();
  const webhooks = useWebhooks();
  const update = useUpdateWebhook();
  const remove = useRemoveWebhook();
  const [open, setOpen] = useState<Open | null>(null);
  const [created, setCreated] = useState<CreatedWebhook | null>(null);
  const items = webhooks.data?.items ?? [];
  const onError = (error: unknown) => toast.error(t(errorMessageKey(error)));

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('webhooks.title')}</CardTitle>
        <CardDescription>{t('webhooks.description')}</CardDescription>
        <CardAction>
          <Button onClick={() => setOpen({ kind: 'form', webhook: null })}>
            <Plus aria-hidden="true" />
            {t('webhooks.add')}
          </Button>
        </CardAction>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {created ? <NewSecret created={created} onDismiss={() => setCreated(null)} /> : null}
        {webhooks.isPending ? <Skeleton className="h-24 w-full" /> : null}
        {webhooks.isError ? (
          <p role="alert" className="text-sm text-destructive">
            {t(errorMessageKey(webhooks.error))}
          </p>
        ) : null}
        {webhooks.isSuccess && items.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('webhooks.empty')}</p>
        ) : null}
        {items.length > 0 ? (
          <ul className="flex flex-col divide-y divide-border">
            {items.map((webhook) => (
              <li key={webhook.id} className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0">
                <WebhookSummary webhook={webhook} />
                <div className="flex flex-wrap gap-2">
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => setOpen({ kind: 'deliveries', webhook })}
                  >
                    {t('webhooks.deliveries')}
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => setOpen({ kind: 'form', webhook })}
                  >
                    {t('common.edit')}
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={update.isPending}
                    onClick={() =>
                      update.mutate(
                        { id: webhook.id, body: { enabled: !webhook.enabled } },
                        { onError },
                      )
                    }
                  >
                    {webhook.enabled ? t('common.deactivate') : t('common.activate')}
                  </Button>
                  <ConfirmAction
                    trigger={
                      <Button variant="outline" size="sm" disabled={remove.isPending}>
                        {t('common.delete')}
                      </Button>
                    }
                    title={t('webhooks.removeTitle', { name: webhook.label })}
                    description={t('webhooks.removeDescription')}
                    confirmLabel={t('common.delete')}
                    onConfirm={() =>
                      remove.mutate(webhook.id, {
                        onSuccess: () => toast.success(t('webhooks.removed')),
                        onError,
                      })
                    }
                  />
                </div>
              </li>
            ))}
          </ul>
        ) : null}
      </CardContent>
      <Dialog open={open !== null} onOpenChange={(next) => (next ? undefined : setOpen(null))}>
        <DialogContent className="max-h-[90vh] overflow-y-auto">
          {open?.kind === 'form' ? (
            <>
              <DialogHeader>
                <DialogTitle>
                  {open.webhook ? t('webhooks.editTitle') : t('webhooks.addTitle')}
                </DialogTitle>
                <DialogDescription>{t('webhooks.formDescription')}</DialogDescription>
              </DialogHeader>
              <WebhookForm
                webhook={open.webhook}
                onSaved={(saved) => {
                  if (saved) {
                    setCreated(saved);
                  }
                  setOpen(null);
                }}
              />
            </>
          ) : null}
          {open?.kind === 'deliveries' ? (
            <>
              <DialogHeader>
                <DialogTitle>
                  {t('webhooks.deliveriesTitle', { name: open.webhook.label })}
                </DialogTitle>
                <DialogDescription>{t('webhooks.deliveriesDescription')}</DialogDescription>
              </DialogHeader>
              <WebhookDeliveries webhookId={open.webhook.id} />
            </>
          ) : null}
        </DialogContent>
      </Dialog>
    </Card>
  );
}

function WebhookSummary({ webhook }: { webhook: WebhookDto }) {
  const t = useT();

  return (
    <div className="flex min-w-0 flex-col gap-1 text-sm">
      <span className="flex flex-wrap items-center gap-2">
        <span className="text-base font-medium break-words">{webhook.label}</span>
        <Badge variant={webhook.enabled ? 'secondary' : 'outline'}>
          {webhook.enabled ? t('common.active') : t('common.inactive')}
        </Badge>
        {webhook.for_ai ? <Badge variant="outline">{t('webhooks.forAiBadge')}</Badge> : null}
      </span>
      <span className="font-mono text-xs break-all text-muted-foreground">{webhook.url}</span>
      <span className="text-muted-foreground">
        {webhook.events.map((event) => t(WEBHOOK_EVENT_LABEL_KEYS[event])).join(' · ')}
      </span>
      {webhook.account_name ? (
        <span className="text-muted-foreground">
          {t('webhooks.actsAs', { name: webhook.account_name })}
        </span>
      ) : null}
    </div>
  );
}

/** The secret of the webhook that was just added. It is in this state only, and goes when it is dismissed or the page is left. */
function NewSecret({ created, onDismiss }: { created: CreatedWebhook; onDismiss: () => void }) {
  const t = useT();

  async function copy() {
    try {
      await navigator.clipboard.writeText(created.secret);
      toast.success(t('common.copied'));
    } catch {
      toast.error(t('common.copyFailed'));
    }
  }

  return (
    <div
      role="status"
      className="flex flex-col gap-3 rounded-lg border border-border bg-muted/40 p-4"
    >
      <p className="font-medium">{t('webhooks.secretTitle', { name: created.webhook.label })}</p>
      <p className="text-sm text-muted-foreground">{t('webhooks.secretDescription')}</p>
      <div className="flex flex-col gap-2 sm:flex-row">
        <Input
          readOnly
          value={created.secret}
          aria-label={t('webhooks.secret')}
          className="font-mono text-xs"
          onFocus={(event) => event.currentTarget.select()}
        />
        <Button type="button" variant="outline" onClick={() => void copy()}>
          <Copy aria-hidden="true" />
          {t('webhooks.copySecret')}
        </Button>
      </div>
      <div>
        <Button type="button" variant="secondary" size="sm" onClick={onDismiss}>
          {t('tokens.dismiss')}
        </Button>
      </div>
    </div>
  );
}
