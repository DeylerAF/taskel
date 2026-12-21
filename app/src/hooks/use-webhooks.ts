import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { retryWhenUnreachable } from '@/lib/api/query';
import {
  listWebhookDeliveries,
  listWebhooks,
  removeWebhook,
  resendWebhookDelivery,
  updateWebhook,
} from '@/lib/api/webhooks';
import type { UpdateWebhook } from '@/types/api';

// TanStack Query hooks of the webhooks (`['webhooks']` and `['webhooks', id, 'deliveries']`). A new webhook is not created by a
// mutation here: its answer holds the secret, and a mutation would keep it in the cache (see `webhook-form.tsx`).

export const WEBHOOKS_KEY = ['webhooks'] as const;

const deliveriesKey = (id: string) => [...WEBHOOKS_KEY, id, 'deliveries'] as const;

export function useWebhooks() {
  return useQuery({ queryKey: WEBHOOKS_KEY, queryFn: listWebhooks, retry: retryWhenUnreachable });
}

export function useUpdateWebhook() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, body }: { id: string; body: UpdateWebhook }) => updateWebhook(id, body),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: WEBHOOKS_KEY }),
  });
}

export function useRemoveWebhook() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => removeWebhook(id),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: WEBHOOKS_KEY }),
  });
}

/** The newest deliveries of a webhook. They are read again every few seconds, because the server sends them on its own. */
export function useWebhookDeliveries(id: string) {
  return useQuery({
    queryKey: deliveriesKey(id),
    queryFn: () => listWebhookDeliveries(id),
    refetchInterval: 5_000,
    retry: retryWhenUnreachable,
  });
}

export function useResendWebhookDelivery(id: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (delivery: string) => resendWebhookDelivery(id, delivery),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: deliveriesKey(id) }),
  });
}
