'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo } from 'react';
import { useForm } from 'react-hook-form';
import { toast } from 'sonner';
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
import { Textarea } from '@/components/ui/textarea';
import { useUpdateStaffTicket } from '@/hooks/use-tickets';
import { errorMessageKey } from '@/lib/api/errors';
import { type Translate, useT } from '@/lib/i18n/i18n-provider';
import { TICKET_LIMITS } from '@/lib/tickets';
import { boundedText, charCount } from '@/lib/validation';
import { z } from '@/lib/zod';
import type { TicketDetailDto, UpdateTicket } from '@/types/api';

interface EditTicketDialogProps {
  ticket: TicketDetailDto;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/**
 * Edits the title, the description and the bug fields of a ticket as staff (`PATCH /tickets/{key}`). The bug fields are shown for
 * every kind, because a ticket keeps them whatever its kind is. Only the fields that changed are sent; a cleared bug field is sent
 * as an empty text. The server writes the change to the ticket's activity. The form starts from the ticket each time it opens.
 */
export function EditTicketDialog({ ticket, open, onOpenChange }: EditTicketDialogProps) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{t('tickets.editTitle')}</DialogTitle>
          <DialogDescription>{t('tickets.editDescription')}</DialogDescription>
        </DialogHeader>
        {open ? <EditTicketForm ticket={ticket} onDone={() => onOpenChange(false)} /> : null}
      </DialogContent>
    </Dialog>
  );
}

/** The limits of the server for each field (docs/milestones/M3-tickets.md, Data model), with the messages the form shows. */
function buildSchema(t: Translate) {
  const within = (max: number) =>
    z.string().refine((value) => charCount(value.trim()) <= max, t('portal.textTooLong', { max }));

  return z.object({
    title: boundedText(1, TICKET_LIMITS.title, t('validation.titleLength')),
    description: z
      .string()
      .trim()
      .refine((value) => value !== '', t('portal.descriptionRequired'))
      .refine(
        (value) => charCount(value) <= TICKET_LIMITS.description,
        t('validation.descriptionLength'),
      ),
    steps: within(TICKET_LIMITS.behaviour),
    expected: within(TICKET_LIMITS.behaviour),
    actual: within(TICKET_LIMITS.behaviour),
    environment: within(TICKET_LIMITS.environment),
  });
}

function EditTicketForm({ ticket, onDone }: { ticket: TicketDetailDto; onDone: () => void }) {
  const t = useT();
  const update = useUpdateStaffTicket();
  const schema = useMemo(() => buildSchema(t), [t]);

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: {
      title: ticket.title,
      description: ticket.description,
      steps: ticket.steps_to_reproduce,
      expected: ticket.expected_behavior,
      actual: ticket.actual_behavior,
      environment: ticket.environment,
    },
  });
  const errors = form.formState.errors;

  const onSubmit = form.handleSubmit((values) => {
    const next = {
      title: values.title.trim(),
      description: values.description.trim(),
      steps_to_reproduce: values.steps.trim(),
      expected_behavior: values.expected.trim(),
      actual_behavior: values.actual.trim(),
      environment: values.environment.trim(),
    };
    const body: UpdateTicket = {};
    if (next.title !== ticket.title) {
      body.title = next.title;
    }
    if (next.description !== ticket.description) {
      body.description = next.description;
    }
    if (next.steps_to_reproduce !== ticket.steps_to_reproduce) {
      body.steps_to_reproduce = next.steps_to_reproduce;
    }
    if (next.expected_behavior !== ticket.expected_behavior) {
      body.expected_behavior = next.expected_behavior;
    }
    if (next.actual_behavior !== ticket.actual_behavior) {
      body.actual_behavior = next.actual_behavior;
    }
    if (next.environment !== ticket.environment) {
      body.environment = next.environment;
    }
    if (Object.keys(body).length === 0) {
      onDone();
      return;
    }
    update.mutate(
      { key: ticket.key, body },
      {
        onSuccess: () => {
          toast.success(t('tickets.saved'));
          onDone();
        },
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="edit-ticket-title">{t('common.title')}</Label>
        <Input
          id="edit-ticket-title"
          autoComplete="off"
          aria-invalid={errors.title ? true : undefined}
          aria-describedby="edit-ticket-title-error"
          {...form.register('title')}
        />
        <FieldError id="edit-ticket-title-error" message={errors.title?.message} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="edit-ticket-description">{t('common.description')}</Label>
        <Textarea
          id="edit-ticket-description"
          className="min-h-32"
          aria-invalid={errors.description ? true : undefined}
          aria-describedby="edit-ticket-description-error"
          {...form.register('description')}
        />
        <FieldError id="edit-ticket-description-error" message={errors.description?.message} />
      </div>
      <section aria-labelledby="edit-ticket-bug-title" className="flex flex-col gap-4">
        <h3 id="edit-ticket-bug-title" className="text-sm font-semibold">
          {t('tickets.bugFields')}
        </h3>
        <div className="flex flex-col gap-2">
          <Label htmlFor="edit-ticket-steps">{t('portal.stepsLabel')}</Label>
          <Textarea
            id="edit-ticket-steps"
            className="min-h-24"
            aria-invalid={errors.steps ? true : undefined}
            aria-describedby="edit-ticket-steps-error"
            {...form.register('steps')}
          />
          <FieldError id="edit-ticket-steps-error" message={errors.steps?.message} />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="edit-ticket-expected">{t('portal.expectedLabel')}</Label>
          <Textarea
            id="edit-ticket-expected"
            className="min-h-20"
            aria-invalid={errors.expected ? true : undefined}
            aria-describedby="edit-ticket-expected-error"
            {...form.register('expected')}
          />
          <FieldError id="edit-ticket-expected-error" message={errors.expected?.message} />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="edit-ticket-actual">{t('portal.actualLabel')}</Label>
          <Textarea
            id="edit-ticket-actual"
            className="min-h-20"
            aria-invalid={errors.actual ? true : undefined}
            aria-describedby="edit-ticket-actual-error"
            {...form.register('actual')}
          />
          <FieldError id="edit-ticket-actual-error" message={errors.actual?.message} />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="edit-ticket-environment">{t('portal.environmentLabel')}</Label>
          <Input
            id="edit-ticket-environment"
            autoComplete="off"
            aria-invalid={errors.environment ? true : undefined}
            aria-describedby="edit-ticket-environment-error"
            {...form.register('environment')}
          />
          <FieldError id="edit-ticket-environment-error" message={errors.environment?.message} />
        </div>
      </section>
      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onDone}>
          {t('common.cancel')}
        </Button>
        <Button type="submit" disabled={update.isPending}>
          {update.isPending ? t('common.saving') : t('common.save')}
        </Button>
      </DialogFooter>
    </form>
  );
}
