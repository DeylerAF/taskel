import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import {
  DRAFT_FIELD_OF,
  FORM_FIELDS,
  FORM_INPUT_IDS,
  FORM_NO_PROJECT,
  TICKET_FORM_DEFAULTS,
  draftTooLong,
  formFieldOf,
  formToDraft,
  formValueOf,
  missingFields,
  type TextLimits,
  type TicketFormValues,
} from './form.ts';

// The mapping between the new-ticket form and the assistant's draft (docs/milestones/M6-assistant.md, App). The form's own rules
// decide what is missing: a title and a description are required, and a bug also asks for its report fields.

const LIMITS: TextLimits = { title: 200, description: 50000, behaviour: 20000, environment: 5000 };

/** A bug with every field written. */
const COMPLETE_BUG: TicketFormValues = {
  kind: 'bug',
  priority: 'high',
  project: 'ACM',
  title: 'Export fails',
  description: 'The monthly export does nothing.',
  steps: '1. Open the report. 2. Press Export.',
  expected: 'A CSV is downloaded.',
  actual: 'Nothing happens.',
  environment: 'Chrome 130',
};

describe('the draft of the form', () => {
  test('holds what the form would send, trimmed, and null for an empty field', () => {
    const draft = formToDraft({
      ...COMPLETE_BUG,
      title: '  Export fails  ',
      expected: '   ',
      environment: ' Chrome 130 ',
    });
    assert.deepEqual(draft, {
      kind: 'bug',
      priority: 'high',
      project: 'ACM',
      title: 'Export fails',
      description: 'The monthly export does nothing.',
      steps_to_reproduce: '1. Open the report. 2. Press Export.',
      expected_behavior: null,
      actual_behavior: 'Nothing happens.',
      environment: 'Chrome 130',
    });
  });

  test('holds no bug field for a question or an improvement, as the form does not send them', () => {
    const draft = formToDraft({ ...COMPLETE_BUG, kind: 'question' });
    assert.equal(draft.steps_to_reproduce, null);
    assert.equal(draft.expected_behavior, null);
    assert.equal(draft.actual_behavior, null);
    assert.equal(draft.environment, null);
    assert.equal(draft.title, 'Export fails');
  });

  test('holds null for the project when the form names none', () => {
    assert.equal(formToDraft({ ...COMPLETE_BUG, project: FORM_NO_PROJECT }).project, null);
    assert.equal(formToDraft({ ...COMPLETE_BUG, project: '  ' }).project, null);
  });

  test('a new ticket starts as a bug of medium priority without a project', () => {
    assert.deepEqual(TICKET_FORM_DEFAULTS, {
      kind: 'bug',
      priority: 'medium',
      project: FORM_NO_PROJECT,
      title: '',
      description: '',
      steps: '',
      expected: '',
      actual: '',
      environment: '',
    });
  });
});

describe('what the form still lacks', () => {
  test('a new bug lacks its title and description, and every report field as recommended', () => {
    assert.deepEqual(missingFields(TICKET_FORM_DEFAULTS), {
      required: ['title', 'description'],
      recommended: ['steps', 'expected', 'actual', 'environment'],
    });
  });

  test('a field of blanks is empty', () => {
    const missing = missingFields({ ...COMPLETE_BUG, title: '   ', description: '\n' });
    assert.deepEqual(missing.required, ['title', 'description']);
  });

  test('a question asks only for the required fields', () => {
    assert.deepEqual(
      missingFields({
        ...TICKET_FORM_DEFAULTS,
        kind: 'question',
        title: 'Why?',
        description: 'Tell me.',
      }),
      {
        required: [],
        recommended: [],
      },
    );
  });

  test('a complete bug lacks nothing', () => {
    assert.deepEqual(missingFields(COMPLETE_BUG), { required: [], recommended: [] });
  });

  test('a bug without its report fields is asked for them, and no other field is', () => {
    const missing = missingFields({ ...COMPLETE_BUG, expected: '', environment: '' });
    assert.deepEqual(missing, { required: [], recommended: ['expected', 'environment'] });
  });
});

describe('the length limits of the draft', () => {
  test('counts characters, not UTF-16 units, as the server does', () => {
    assert.equal(
      draftTooLong(formToDraft({ ...COMPLETE_BUG, title: '😀'.repeat(200) }), LIMITS),
      false,
    );
    assert.equal(
      draftTooLong(formToDraft({ ...COMPLETE_BUG, title: '😀'.repeat(201) }), LIMITS),
      true,
    );
  });

  test('checks each text against its own limit', () => {
    const base = formToDraft(COMPLETE_BUG);
    assert.equal(draftTooLong(base, LIMITS), false);
    assert.equal(draftTooLong({ ...base, title: 'x'.repeat(201) }, LIMITS), true);
    assert.equal(draftTooLong({ ...base, description: 'x'.repeat(50001) }, LIMITS), true);
    assert.equal(draftTooLong({ ...base, steps_to_reproduce: 'x'.repeat(20001) }, LIMITS), true);
    assert.equal(draftTooLong({ ...base, actual_behavior: 'x'.repeat(20001) }, LIMITS), true);
    assert.equal(draftTooLong({ ...base, environment: 'x'.repeat(5001) }, LIMITS), true);
  });
});

describe('the names of the fields', () => {
  test('every form field has the name of its draft field, and back', () => {
    for (const field of FORM_FIELDS) {
      assert.equal(formFieldOf(DRAFT_FIELD_OF[field]), field);
    }
    assert.equal(formFieldOf('steps_to_reproduce'), 'steps');
    assert.equal(formFieldOf('unknown_field'), null);
  });

  test('every field has its own input', () => {
    const ids = FORM_FIELDS.map((field) => FORM_INPUT_IDS[field]);
    assert.equal(new Set(ids).size, FORM_FIELDS.length);
  });

  test('an empty draft field is the empty value of the form, and no project is the "none" choice', () => {
    assert.equal(formValueOf('title', null), '');
    assert.equal(formValueOf('project', null), FORM_NO_PROJECT);
    assert.equal(formValueOf('priority', 'high'), 'high');
  });
});
