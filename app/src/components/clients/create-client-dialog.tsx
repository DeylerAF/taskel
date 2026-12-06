'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo } from 'react';
import { useForm } from 'react-hook-form';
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
import { useCreateClient } from '@/hooks/use-clients';
import { SLUG_PATTERN } from '@/lib/accounts';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { boundedText } from '@/lib/validation';
import type { CreateClient } from '@/types/api';

interface CreateClientDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/** Creates a client. It starts without permission for the AI assistant; the edit form changes that. */
export function CreateClientDialog({ open, onOpenChange }: CreateClientDialogProps) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('clients.createTitle')}</DialogTitle>
          <DialogDescription>{t('clients.createDescription')}</DialogDescription>
        </DialogHeader>
        <CreateClientForm onDone={() => onOpenChange(false)} />
      </DialogContent>
    </Dialog>
  );
}

function CreateClientForm({ onDone }: { onDone: () => void }) {
  const t = useT();
  const create = useCreateClient();

  const schema = useMemo(
    () =>
      z.object({
        name: boundedText(1, 120, t('validation.nameLength')),
        slug: z
          .string()
          .trim()
          .refine(
            (value) => value === '' || SLUG_PATTERN.test(value.toLowerCase()),
            t('validation.slug'),
          ),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: { name: '', slug: '' },
  });
  const nameError = form.formState.errors.name?.message;
  const slugError = form.formState.errors.slug?.message;

  const onSubmit = form.handleSubmit((values) => {
    const body: CreateClient = {
      name: values.name,
      // A blank identifier is derived from the name by the server.
      slug: values.slug === '' ? null : values.slug.toLowerCase(),
    };
    create.mutate(body, {
      onSuccess: () => {
        toast.success(t('clients.created'));
        onDone();
      },
      onError: (error) =>
        toast.error(t(errorMessageKeyWith(error, { conflict: 'clients.slugTaken' }))),
    });
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="create-client-name">{t('common.name')}</Label>
        <Input
          id="create-client-name"
          autoComplete="off"
          aria-invalid={nameError ? true : undefined}
          aria-describedby={nameError ? 'create-client-name-error' : undefined}
          {...form.register('name')}
        />
        <FieldError id="create-client-name-error" message={nameError} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="create-client-slug">{t('clients.slug')}</Label>
        <Input
          id="create-client-slug"
          autoComplete="off"
          className="font-mono"
          aria-invalid={slugError ? true : undefined}
          aria-describedby={slugError ? 'create-client-slug-error' : 'create-client-slug-hint'}
          {...form.register('slug')}
        />
        {slugError ? null : (
          <p id="create-client-slug-hint" className="text-sm text-muted-foreground">
            {t('clients.slugHint')}
          </p>
        )}
        <FieldError id="create-client-slug-error" message={slugError} />
      </div>
      <DialogFooter>
        <Button type="submit" disabled={create.isPending}>
          {create.isPending ? t('common.saving') : t('clients.createSubmit')}
        </Button>
      </DialogFooter>
    </form>
  );
}
