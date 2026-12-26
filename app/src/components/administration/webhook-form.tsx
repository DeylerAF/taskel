'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useQueryClient } from '@tanstack/react-query';
import { useMemo, useState } from 'react';
import { Controller, useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { FieldError } from '@/components/common/field-error';
import { SwitchField } from '@/components/common/switch-field';
import { Button } from '@/components/ui/button';
import { DialogFooter } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { useUsers } from '@/hooks/use-users';
import { WEBHOOKS_KEY } from '@/hooks/use-webhooks';
import { ApiError } from '@/lib/api/client';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { createWebhook, updateWebhook } from '@/lib/api/webhooks';
import { useT } from '@/lib/i18n/i18n-provider';
import { boundedText } from '@/lib/validation';
import { WEBHOOK_EVENTS, WEBHOOK_EVENT_LABEL_KEYS } from '@/lib/webhooks';
import { z } from '@/lib/zod';
import type { CreatedWebhook, WebhookDto, WebhookEvent } from '@/types/api';

/** The value of the account choice that means "no account". */
const NO_ACCOUNT = 'none';

interface WebhookValues {
  label: string;
  url: string;
  events: WebhookEvent[];
  for_ai: boolean;
  account_id: string;
}

interface WebhookFormProps {
  /** The webhook to change, or null to add one. */
  webhook: WebhookDto | null;
  /** Called when the server has saved it. A new webhook comes with its secret, which is kept nowhere else. */
  onSaved: (created: CreatedWebhook | null) => void;
}

/** Adds a webhook or changes one. The requests are plain calls: a mutation would keep the new secret in its cache. */
export function WebhookForm({ webhook, onSaved }: WebhookFormProps) {
  const t = useT();
  const queryClient = useQueryClient();
  const staff = useUsers({ kind: 'staff', active: true, limit: 200 });
  const [saving, setSaving] = useState(false);

  const schema = useMemo(
    () =>
      z.object({
        label: boundedText(1, 80, t('webhooks.validation.label')),
        url: z
          .string()
          .trim()
          .max(500, t('webhooks.validation.url'))
          .refine((value) => /^https?:\/\/\S+$/i.test(value), t('webhooks.validation.url')),
        events: z.array(z.enum(WEBHOOK_EVENTS)).min(1, t('webhooks.validation.events')),
        for_ai: z.boolean(),
        account_id: z.string(),
      }),
    [t],
  );

  const form = useForm<WebhookValues>({
    resolver: zodResolver(schema),
    defaultValues: {
      label: webhook?.label ?? '',
      url: webhook?.url ?? '',
      events: webhook?.events ?? [],
      for_ai: webhook?.for_ai ?? true,
      account_id: webhook?.account_id ?? NO_ACCOUNT,
    },
  });
  const errors = form.formState.errors;

  // The account of a saved webhook may be inactive now, so it is offered even when the list of active staff lacks it.
  const accounts = (staff.data?.items ?? []).map(({ id, name }) => ({ id, name }));
  if (webhook?.account_id && !accounts.some(({ id }) => id === webhook.account_id)) {
    accounts.push({ id: webhook.account_id, name: webhook.account_name ?? t('common.unknown') });
  }

  const onSubmit = form.handleSubmit(async ({ account_id, ...values }) => {
    const body = { ...values, account_id: account_id === NO_ACCOUNT ? null : account_id };
    setSaving(true);
    try {
      const created = webhook ? null : await createWebhook(body);
      if (webhook) {
        await updateWebhook(webhook.id, body);
        toast.success(t('webhooks.saved'));
      }
      onSaved(created);
      await queryClient.invalidateQueries({ queryKey: WEBHOOKS_KEY });
    } catch (error) {
      if (error instanceof ApiError && 'url' in error.fields) {
        form.setError('url', { message: t('webhooks.addressRefused') }, { shouldFocus: true });
      } else {
        toast.error(t(errorMessageKeyWith(error, { conflict: 'webhooks.labelTaken' })));
      }
    } finally {
      setSaving(false);
    }
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="webhook-label">{t('common.name')}</Label>
        <Input
          id="webhook-label"
          autoComplete="off"
          aria-invalid={errors.label ? true : undefined}
          aria-describedby={errors.label ? 'webhook-label-error' : undefined}
          {...form.register('label')}
        />
        <FieldError id="webhook-label-error" message={errors.label?.message} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="webhook-url">{t('webhooks.url')}</Label>
        <Input
          id="webhook-url"
          type="url"
          autoComplete="off"
          placeholder="https://"
          aria-invalid={errors.url ? true : undefined}
          aria-describedby={errors.url ? 'webhook-url-error' : undefined}
          {...form.register('url')}
        />
        <FieldError id="webhook-url-error" message={errors.url?.message} />
      </div>
      <Controller
        control={form.control}
        name="events"
        render={({ field }) => (
          <fieldset
            className="flex flex-col gap-2"
            aria-describedby={errors.events ? 'webhook-events-error' : undefined}
          >
            <legend className="mb-2 text-sm font-medium">{t('webhooks.events')}</legend>
            {WEBHOOK_EVENTS.map((event) => (
              <label key={event} className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  className="size-4 accent-primary"
                  checked={field.value.includes(event)}
                  onChange={(change) =>
                    field.onChange(
                      change.target.checked
                        ? [...field.value, event]
                        : field.value.filter((other) => other !== event),
                    )
                  }
                />
                {t(WEBHOOK_EVENT_LABEL_KEYS[event])}
              </label>
            ))}
            <FieldError id="webhook-events-error" message={errors.events?.message} />
          </fieldset>
        )}
      />
      <Controller
        control={form.control}
        name="account_id"
        render={({ field }) => (
          <div className="flex flex-col gap-2">
            <Label htmlFor="webhook-account">{t('webhooks.account')}</Label>
            <Select value={field.value} onValueChange={field.onChange}>
              <SelectTrigger
                id="webhook-account"
                className="w-full"
                aria-describedby="webhook-account-hint"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={NO_ACCOUNT}>{t('webhooks.noAccount')}</SelectItem>
                {accounts.map((account) => (
                  <SelectItem key={account.id} value={account.id}>
                    {account.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <p id="webhook-account-hint" className="text-sm text-muted-foreground">
              {t('webhooks.accountHint')}
            </p>
          </div>
        )}
      />
      <Controller
        control={form.control}
        name="for_ai"
        render={({ field }) => (
          <SwitchField
            id="webhook-for-ai"
            label={t('webhooks.forAi')}
            hint={t('webhooks.forAiHint')}
            checked={field.value}
            onCheckedChange={field.onChange}
          />
        )}
      />
      <DialogFooter>
        <Button type="submit" disabled={saving}>
          {saving ? t('common.saving') : t('common.save')}
        </Button>
      </DialogFooter>
    </form>
  );
}
