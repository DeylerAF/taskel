import type { Translate } from '@/lib/i18n/i18n-provider';
import { TICKET_LIMITS } from '@/lib/tickets';
import { boundedText, charCount } from '@/lib/validation';
import { z } from '@/lib/zod';

/** The fields the bug checks read, named so that the checks are typed on the object they refine. */
interface TicketFormBase {
  kind: string;
  steps: string;
  expected: string;
  actual: string;
  environment: string;
}

/**
 * The rules of the ticket form, as the server states them (docs/milestones/M3-tickets.md, Rules). The client's new-ticket
 * form and the staff's form for a client share them; the staff form adds its own fields (the client and the reporter) with
 * `z.intersection`. The bug fields are checked only for a bug, the kind they belong to, so a long text left in a hidden field
 * of another kind does not block the form.
 */
export function ticketFormSchema(t: Translate) {
  return z
    .object({
      kind: z.string(),
      title: boundedText(1, TICKET_LIMITS.title, t('validation.titleLength')),
      description: z
        .string()
        .trim()
        .refine((value) => value !== '', t('portal.descriptionRequired'))
        .refine(
          (value) => charCount(value) <= TICKET_LIMITS.description,
          t('validation.descriptionLength'),
        ),
      project: z.string(),
      priority: z.string(),
      steps: z.string(),
      expected: z.string(),
      actual: z.string(),
      environment: z.string(),
    })
    .refine(
      (values: TicketFormBase) =>
        values.kind !== 'bug' || charCount(values.steps.trim()) <= TICKET_LIMITS.behaviour,
      { message: t('portal.textTooLong', { max: TICKET_LIMITS.behaviour }), path: ['steps'] },
    )
    .refine(
      (values: TicketFormBase) =>
        values.kind !== 'bug' || charCount(values.expected.trim()) <= TICKET_LIMITS.behaviour,
      { message: t('portal.textTooLong', { max: TICKET_LIMITS.behaviour }), path: ['expected'] },
    )
    .refine(
      (values: TicketFormBase) =>
        values.kind !== 'bug' || charCount(values.actual.trim()) <= TICKET_LIMITS.behaviour,
      { message: t('portal.textTooLong', { max: TICKET_LIMITS.behaviour }), path: ['actual'] },
    )
    .refine(
      (values: TicketFormBase) =>
        values.kind !== 'bug' || charCount(values.environment.trim()) <= TICKET_LIMITS.environment,
      {
        message: t('portal.textTooLong', { max: TICKET_LIMITS.environment }),
        path: ['environment'],
      },
    );
}
