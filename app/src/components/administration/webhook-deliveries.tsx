'use client';

import { toast } from 'sonner';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Skeleton } from '@/components/ui/skeleton';
import { useResendWebhookDelivery, useWebhookDeliveries } from '@/hooks/use-webhooks';
import { errorMessageKey } from '@/lib/api/errors';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import {
  DELIVERY_ERROR_LABEL_KEYS,
  DELIVERY_STATE_LABEL_KEYS,
  WEBHOOK_EVENTS,
  WEBHOOK_EVENT_LABEL_KEYS,
} from '@/lib/webhooks';
import type { DeliveryState, WebhookDeliveryDto } from '@/types/api';

const STATE_VARIANT: Record<DeliveryState, 'secondary' | 'outline' | 'destructive'> = {
  pending: 'outline',
  delivered: 'secondary',
  failed: 'destructive',
};

/** The newest deliveries of a webhook: what each one told, how it ended, and a button to send a finished one again. */
export function WebhookDeliveries({ webhookId }: { webhookId: string }) {
  const t = useT();
  const deliveries = useWebhookDeliveries(webhookId);
  const resend = useResendWebhookDelivery(webhookId);
  const items = deliveries.data?.items ?? [];

  if (deliveries.isPending) {
    return <Skeleton className="h-24 w-full" />;
  }
  if (deliveries.isError) {
    return (
      <p role="alert" className="text-sm text-destructive">
        {t(errorMessageKey(deliveries.error))}
      </p>
    );
  }
  if (items.length === 0) {
    return <p className="text-sm text-muted-foreground">{t('webhooks.noDeliveries')}</p>;
  }
  return (
    <ul className="flex max-h-[60vh] flex-col divide-y divide-border overflow-y-auto">
      {items.map((delivery) => (
        <DeliveryItem
          key={delivery.id}
          delivery={delivery}
          disabled={resend.isPending}
          onResend={() =>
            resend.mutate(delivery.id, {
              onSuccess: () => toast.success(t('webhooks.resent')),
              onError: (error) => toast.error(t(errorMessageKey(error))),
            })
          }
        />
      ))}
    </ul>
  );
}

interface DeliveryItemProps {
  delivery: WebhookDeliveryDto;
  disabled: boolean;
  onResend: () => void;
}

function DeliveryItem({ delivery, disabled, onResend }: DeliveryItemProps) {
  const t = useT();
  const { locale } = useI18n();
  const user = useCurrentUser();
  const event = WEBHOOK_EVENTS.find((known) => known === delivery.event);
  const when = (value: string | null) => formatDateTime(value, locale, user.timezone);

  return (
    <li className="flex flex-wrap items-start justify-between gap-3 py-3">
      <div className="flex min-w-0 flex-col gap-1 text-sm">
        <span className="flex flex-wrap items-center gap-2">
          <span className="font-medium">
            {event ? t(WEBHOOK_EVENT_LABEL_KEYS[event]) : delivery.event}
          </span>
          <span className="font-mono text-xs">{delivery.subject}</span>
          <Badge variant={STATE_VARIANT[delivery.state]}>
            {t(DELIVERY_STATE_LABEL_KEYS[delivery.state])}
          </Badge>
        </span>
        <span className="text-muted-foreground">
          {when(delivery.created_at)} · {t('webhooks.attempts', { count: delivery.attempts })}
        </span>
        {delivery.last_error ? (
          <span className="text-destructive">
            {t(DELIVERY_ERROR_LABEL_KEYS[delivery.last_error], {
              status: delivery.last_status ?? '',
            })}
          </span>
        ) : null}
        {delivery.next_at && delivery.attempts > 0 ? (
          <span className="text-muted-foreground">
            {t('webhooks.nextAttempt', { date: when(delivery.next_at) })}
          </span>
        ) : null}
      </div>
      {delivery.state === 'pending' ? null : (
        <Button variant="outline" size="sm" disabled={disabled} onClick={onResend}>
          {t('webhooks.resend')}
        </Button>
      )}
    </li>
  );
}
