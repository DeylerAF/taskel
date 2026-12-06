'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo, useState } from 'react';
import { Controller, useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { FieldError } from '@/components/common/field-error';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { useRefreshModelSettings } from '@/hooks/use-model-connections';
import { API_KEY_PATTERN, MODEL_PROVIDERS, PROVIDER_LABEL_KEYS } from '@/lib/ai-models';
import { createModelConnection, updateModelConnection } from '@/lib/api/model-connections';
import { errorMessageKey, errorMessageKeyWith } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { boundedText, isOneOf } from '@/lib/validation';
import type { ModelConnectionDto, ModelProvider } from '@/types/api';

// The forms that send a provider key. A key is typed into a password field that is never pre-filled, it goes out in one
// request, and the field is emptied when that request ends, whatever its answer. The request is a plain call and not a
// TanStack mutation: a mutation keeps its variables (the key) in the cache until it is collected. The key is not in the
// address, in web storage or in the query cache, and it is not in an answer of the server either.

/** The key field's attributes: no browser or password manager may fill it with a saved password. */
const KEY_INPUT_PROPS = {
  type: 'password' as const,
  // Chrome ignores `autocomplete="off"` on a password field, so the field declares that it is a new password.
  autoComplete: 'new-password',
  autoCapitalize: 'off' as const,
  autoCorrect: 'off' as const,
  spellCheck: false,
  'data-1p-ignore': true,
  'data-lpignore': 'true',
};

function keySchema(message: string) {
  return z
    .string()
    .trim()
    .refine((value) => API_KEY_PATTERN.test(value), message);
}

interface AddConnectionDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/** Adds a connection: a provider, a name and the key. The key is not checked against the provider here: a test does that. */
export function AddConnectionDialog({ open, onOpenChange }: AddConnectionDialogProps) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('aiModels.connections.addTitle')}</DialogTitle>
          <DialogDescription>{t('aiModels.connections.addDescription')}</DialogDescription>
        </DialogHeader>
        <AddConnectionForm onDone={() => onOpenChange(false)} />
      </DialogContent>
    </Dialog>
  );
}

interface AddValues {
  provider: ModelProvider;
  label: string;
  api_key: string;
}

function AddConnectionForm({ onDone }: { onDone: () => void }) {
  const t = useT();
  const refresh = useRefreshModelSettings();
  const [saving, setSaving] = useState(false);

  const schema = useMemo(
    () =>
      z.object({
        provider: z.enum(MODEL_PROVIDERS, { error: t('aiModels.validation.provider') }),
        label: boundedText(1, 80, t('aiModels.validation.label')),
        api_key: keySchema(t('aiModels.validation.key')),
      }),
    [t],
  );

  const form = useForm<AddValues>({
    resolver: zodResolver(schema),
    defaultValues: { provider: 'meta', label: '', api_key: '' },
  });
  const providerError = form.formState.errors.provider?.message;
  const labelError = form.formState.errors.label?.message;
  const keyError = form.formState.errors.api_key?.message;

  const onSubmit = form.handleSubmit(async (values) => {
    setSaving(true);
    try {
      await createModelConnection({
        label: values.label,
        provider: values.provider,
        api_key: values.api_key,
      });
      await refresh();
      toast.success(t('aiModels.connections.created'));
      onDone();
    } catch (error) {
      toast.error(t(errorMessageKeyWith(error, { conflict: 'aiModels.connections.labelTaken' })));
    } finally {
      // The key is kept nowhere once the request has ended: the field is emptied whatever the answer was.
      form.resetField('api_key');
      setSaving(false);
    }
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="connection-provider">{t('aiModels.connections.provider')}</Label>
        <Controller
          control={form.control}
          name="provider"
          render={({ field }) => (
            <Select
              value={field.value}
              onValueChange={(next) => {
                if (isOneOf(MODEL_PROVIDERS, next)) {
                  field.onChange(next);
                }
              }}
            >
              <SelectTrigger id="connection-provider" className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {MODEL_PROVIDERS.map((provider) => (
                  <SelectItem key={provider} value={provider}>
                    {t(PROVIDER_LABEL_KEYS[provider])}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        />
        <FieldError id="connection-provider-error" message={providerError} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="connection-name">{t('aiModels.connections.name')}</Label>
        <Input
          id="connection-name"
          autoComplete="off"
          aria-invalid={labelError ? true : undefined}
          aria-describedby={labelError ? 'connection-name-error' : 'connection-name-hint'}
          {...form.register('label')}
        />
        {labelError ? null : (
          <p id="connection-name-hint" className="text-sm text-muted-foreground">
            {t('aiModels.connections.nameHint')}
          </p>
        )}
        <FieldError id="connection-name-error" message={labelError} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="connection-key">{t('aiModels.connections.key')}</Label>
        <Input
          id="connection-key"
          className="font-mono"
          aria-invalid={keyError ? true : undefined}
          aria-describedby={keyError ? 'connection-key-error' : 'connection-key-hint'}
          {...KEY_INPUT_PROPS}
          {...form.register('api_key')}
        />
        {keyError ? null : (
          <p id="connection-key-hint" className="text-sm text-muted-foreground">
            {t('aiModels.connections.keyHint')}
          </p>
        )}
        <FieldError id="connection-key-error" message={keyError} />
      </div>
      <DialogFooter>
        <Button type="submit" disabled={saving}>
          {saving ? t('common.saving') : t('aiModels.connections.save')}
        </Button>
      </DialogFooter>
    </form>
  );
}

interface ReplaceKeyDialogProps {
  /** The connection whose key is replaced, or null when the dialog is closed. */
  connection: ModelConnectionDto | null;
  onClose: () => void;
}

/** Replaces the key of one connection. The new key replaces the stored one at once; the old one is not shown again either. */
export function ReplaceKeyDialog({ connection, onClose }: ReplaceKeyDialogProps) {
  const t = useT();

  return (
    <Dialog
      open={connection !== null}
      onOpenChange={(open) => {
        if (!open) {
          onClose();
        }
      }}
    >
      <DialogContent>
        {connection ? (
          <>
            <DialogHeader>
              <DialogTitle>
                {t('aiModels.connections.replaceTitle', { name: connection.label })}
              </DialogTitle>
              <DialogDescription>{t('aiModels.connections.replaceDescription')}</DialogDescription>
            </DialogHeader>
            <ReplaceKeyForm connectionId={connection.id} onDone={onClose} />
          </>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}

function ReplaceKeyForm({ connectionId, onDone }: { connectionId: string; onDone: () => void }) {
  const t = useT();
  const refresh = useRefreshModelSettings();
  const [saving, setSaving] = useState(false);

  const schema = useMemo(() => z.object({ api_key: keySchema(t('aiModels.validation.key')) }), [t]);

  const form = useForm<{ api_key: string }>({
    resolver: zodResolver(schema),
    defaultValues: { api_key: '' },
  });
  const keyError = form.formState.errors.api_key?.message;

  const onSubmit = form.handleSubmit(async (values) => {
    setSaving(true);
    try {
      await updateModelConnection(connectionId, { api_key: values.api_key });
      await refresh();
      toast.success(t('aiModels.connections.keyReplaced'));
      onDone();
    } catch (error) {
      toast.error(t(errorMessageKey(error)));
    } finally {
      form.resetField('api_key');
      setSaving(false);
    }
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="replace-key-value">{t('aiModels.connections.key')}</Label>
        <Input
          id="replace-key-value"
          className="font-mono"
          aria-invalid={keyError ? true : undefined}
          aria-describedby={keyError ? 'replace-key-error' : 'replace-key-hint'}
          {...KEY_INPUT_PROPS}
          {...form.register('api_key')}
        />
        {keyError ? null : (
          <p id="replace-key-hint" className="text-sm text-muted-foreground">
            {t('aiModels.connections.keyHint')}
          </p>
        )}
        <FieldError id="replace-key-error" message={keyError} />
      </div>
      <DialogFooter>
        <Button type="submit" disabled={saving}>
          {saving ? t('common.saving') : t('aiModels.connections.saveKey')}
        </Button>
      </DialogFooter>
    </form>
  );
}
