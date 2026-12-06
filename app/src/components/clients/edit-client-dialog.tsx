'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo } from 'react';
import { Controller, useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { DetailItem } from '@/components/common/detail-item';
import { FieldError } from '@/components/common/field-error';
import { SwitchField } from '@/components/common/switch-field';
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
import { useUpdateClient } from '@/hooks/use-clients';
import { errorMessageKey } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { boundedText } from '@/lib/validation';
import type { ClientDto, UpdateClient } from '@/types/api';

interface EditClientDialogProps {
  /** The client to edit, or null while the dialog is closed. */
  client: ClientDto | null;
  onClose: () => void;
}

/**
 * Edits a client: its name, whether it is active, and whether its ticket text may go to an AI model. The identifier
 * never changes, so it is only shown. Only the fields that changed are sent.
 */
export function EditClientDialog({ client, onClose }: EditClientDialogProps) {
  return (
    <Dialog
      open={client !== null}
      onOpenChange={(open) => {
        if (!open) {
          onClose();
        }
      }}
    >
      <DialogContent>
        {client ? <EditClientForm key={client.id} client={client} onDone={onClose} /> : null}
      </DialogContent>
    </Dialog>
  );
}

function EditClientForm({ client, onDone }: { client: ClientDto; onDone: () => void }) {
  const t = useT();
  const update = useUpdateClient();

  const schema = useMemo(
    () =>
      z.object({
        name: boundedText(1, 120, t('validation.nameLength')),
        ai_enabled: z.boolean(),
        is_active: z.boolean(),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: {
      name: client.name,
      ai_enabled: client.ai_enabled,
      is_active: client.is_active,
    },
  });
  const nameError = form.formState.errors.name?.message;

  const onSubmit = form.handleSubmit((values) => {
    const body: UpdateClient = {};
    if (values.name !== client.name) {
      body.name = values.name;
    }
    if (values.ai_enabled !== client.ai_enabled) {
      body.ai_enabled = values.ai_enabled;
    }
    if (values.is_active !== client.is_active) {
      body.is_active = values.is_active;
    }
    if (Object.keys(body).length === 0) {
      onDone();
      return;
    }
    update.mutate(
      { id: client.id, body },
      {
        onSuccess: () => {
          toast.success(t('clients.saved'));
          onDone();
        },
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  });

  return (
    <>
      <DialogHeader>
        <DialogTitle>{t('clients.editTitle')}</DialogTitle>
        <DialogDescription>{t('clients.editDescription')}</DialogDescription>
      </DialogHeader>
      <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
        <dl className="grid gap-4">
          <DetailItem label={t('clients.slug')} value={client.slug} />
        </dl>
        <div className="flex flex-col gap-2">
          <Label htmlFor="edit-client-name">{t('common.name')}</Label>
          <Input
            id="edit-client-name"
            autoComplete="off"
            aria-invalid={nameError ? true : undefined}
            aria-describedby={nameError ? 'edit-client-name-error' : undefined}
            {...form.register('name')}
          />
          <FieldError id="edit-client-name-error" message={nameError} />
        </div>
        <Controller
          control={form.control}
          name="ai_enabled"
          render={({ field }) => (
            <SwitchField
              id="edit-client-ai"
              label={t('clients.ai')}
              hint={t('clients.aiHint')}
              checked={field.value}
              onCheckedChange={field.onChange}
            />
          )}
        />
        <Controller
          control={form.control}
          name="is_active"
          render={({ field }) => (
            <SwitchField
              id="edit-client-active"
              label={t('clients.active')}
              hint={t('clients.activeHint')}
              checked={field.value}
              onCheckedChange={field.onChange}
            />
          )}
        />
        <DialogFooter>
          <Button type="submit" disabled={update.isPending}>
            {update.isPending ? t('common.saving') : t('common.save')}
          </Button>
        </DialogFooter>
      </form>
    </>
  );
}
