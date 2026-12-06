// The new-ticket form as the assistant reads and writes it (docs/milestones/M6-assistant.md, App). The form stays the one that
// checks and sends a ticket (docs/milestones/M3-tickets.md): this module maps its values to the assistant's draft and back, and
// says what the form still lacks by its own rules. Nothing here sends anything.
//
// This module imports only types, so the node tests (`pnpm -C app test`) run it as it is.

import type { MessageKey } from '@/lib/i18n/i18n-provider';
import type { AssistantDraft, TicketKind, TicketPriority } from '@/types/api';

/** The fields of the new-ticket form, named as the form names them (the draft names them differently, see `DRAFT_FIELD_OF`). */
export const FORM_FIELDS = [
  'kind',
  'priority',
  'project',
  'title',
  'description',
  'steps',
  'expected',
  'actual',
  'environment',
] as const;

export type FormField = (typeof FORM_FIELDS)[number];

/** The values of the new-ticket form. Every field is a string, as the inputs and the selects hold them. */
export interface TicketFormValues {
  kind: string;
  priority: string;
  project: string;
  title: string;
  description: string;
  steps: string;
  expected: string;
  actual: string;
  environment: string;
}

/** The value of the project select that means no project. */
export const FORM_NO_PROJECT = 'none';

/** The values a new ticket starts with: a bug, of medium priority, without a project. */
export const TICKET_FORM_DEFAULTS: TicketFormValues = {
  kind: 'bug',
  priority: 'medium',
  project: FORM_NO_PROJECT,
  title: '',
  description: '',
  steps: '',
  expected: '',
  actual: '',
  environment: '',
};

/** The id of the input or select of each field, so that the chat can move the focus to it. */
export const FORM_INPUT_IDS: Record<FormField, string> = {
  kind: 'ticket-kind',
  priority: 'ticket-priority',
  project: 'ticket-project',
  title: 'ticket-title',
  description: 'ticket-description',
  steps: 'ticket-steps',
  expected: 'ticket-expected',
  actual: 'ticket-actual',
  environment: 'ticket-environment',
};

/** The label of each field, the words the form itself shows. */
export const FORM_FIELD_LABEL_KEYS: Record<FormField, MessageKey> = {
  kind: 'common.type',
  priority: 'tasks.priorityLabel',
  project: 'common.project',
  title: 'common.title',
  description: 'common.description',
  steps: 'portal.stepsLabel',
  expected: 'portal.expectedLabel',
  actual: 'portal.actualLabel',
  environment: 'portal.environmentLabel',
};

/** The name of each form field in the assistant's draft (the names of the tool and of the ticket API). */
export const DRAFT_FIELD_OF: Record<FormField, keyof AssistantDraft> = {
  kind: 'kind',
  priority: 'priority',
  project: 'project',
  title: 'title',
  description: 'description',
  steps: 'steps_to_reproduce',
  expected: 'expected_behavior',
  actual: 'actual_behavior',
  environment: 'environment',
};

/** The fields a bug asks for. The form shows them only for a bug, and sends them only for a bug. */
export const BUG_FIELDS: readonly FormField[] = ['steps', 'expected', 'actual', 'environment'];

/** The length limits of the ticket text, in characters (the server's and the form's, `TICKET_LIMITS`). */
export interface TextLimits {
  title: number;
  description: number;
  /** Steps to reproduce, expected behaviour and actual behaviour. */
  behaviour: number;
  environment: number;
}

/** What the form still lacks: the required fields (the form refuses them empty) and, for a bug, the recommended ones. */
export interface MissingFields {
  required: FormField[];
  recommended: FormField[];
}

/** The length of a text in characters, counted as the server counts them (Unicode characters). */
export function charCount(text: string): number {
  return Array.from(text).length;
}

function textOrNull(value: string): string | null {
  const trimmed = value.trim();
  return trimmed === '' ? null : trimmed;
}

/**
 * The draft of the form: what the form would send, field by field, `null` for an empty one. The bug fields are part of the draft
 * only for a bug, as the form sends them only for a bug (docs/milestones/M3-tickets.md, App).
 */
export function formToDraft(values: TicketFormValues): AssistantDraft {
  const bug = values.kind === 'bug';
  return {
    // The select offers only the kinds and priorities of the form; the server checks the values again.
    kind: values.kind === '' ? null : (values.kind as TicketKind),
    priority: values.priority === '' ? null : (values.priority as TicketPriority),
    project: values.project === FORM_NO_PROJECT ? null : textOrNull(values.project),
    title: textOrNull(values.title),
    description: textOrNull(values.description),
    steps_to_reproduce: bug ? textOrNull(values.steps) : null,
    expected_behavior: bug ? textOrNull(values.expected) : null,
    actual_behavior: bug ? textOrNull(values.actual) : null,
    environment: bug ? textOrNull(values.environment) : null,
  };
}

/**
 * What the form still lacks, by its own rules: a title and a description are required (the form refuses them empty), and a bug
 * also asks for its steps, what was expected, what happened and the environment (the recommended fields).
 */
export function missingFields(values: TicketFormValues): MissingFields {
  const required: FormField[] = [];
  if (values.title.trim() === '') {
    required.push('title');
  }
  if (values.description.trim() === '') {
    required.push('description');
  }
  const recommended =
    values.kind === 'bug' ? BUG_FIELDS.filter((field) => values[field].trim() === '') : [];
  return { required, recommended };
}

function exceeds(text: string | null, max: number): boolean {
  return text !== null && charCount(text) > max;
}

/** True when a text of the draft is longer than the ticket allows, so the server would refuse the whole message. */
export function draftTooLong(draft: AssistantDraft, limits: TextLimits): boolean {
  return (
    exceeds(draft.title, limits.title) ||
    exceeds(draft.description, limits.description) ||
    exceeds(draft.steps_to_reproduce, limits.behaviour) ||
    exceeds(draft.expected_behavior, limits.behaviour) ||
    exceeds(draft.actual_behavior, limits.behaviour) ||
    exceeds(draft.environment, limits.environment)
  );
}

/** The value the form holds for a draft value: an empty draft field is an empty field, and no project is the "none" choice. */
export function formValueOf(field: FormField, value: string | null): string {
  if (value !== null) {
    return value;
  }
  return field === 'project' ? FORM_NO_PROJECT : '';
}

/** The form field of a draft field name (`steps_to_reproduce` is `steps`), or null for a name the form does not hold. */
export function formFieldOf(draftName: string): FormField | null {
  return FORM_FIELDS.find((field) => DRAFT_FIELD_OF[field] === draftName) ?? null;
}

/** True when a name is a field of the form (the names the chat reports as changed are form fields). */
export function isFormField(name: string): name is FormField {
  return (FORM_FIELDS as readonly string[]).includes(name);
}
