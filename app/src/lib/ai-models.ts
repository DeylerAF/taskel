import type { MessageKey } from '@/lib/i18n/i18n-provider';
import type { Effort, ModelOption, ModelProvider, OffReason, TestResult } from '@/types/api';

/**
 * The models that each connection's last test listed, by connection ID. The panel keeps them for the page's visit (the server
 * keeps only the result of the test); an empty list means none, and the suggestions are the provider's then.
 */
export type TestedModels = Readonly<Record<string, readonly ModelOption[]>>;

// The rules and the words of the AI models panel (docs/milestones/M6-assistant.md, "Model connections and the administration
// panel" and "Providers"). The server decides every one of them and checks them again; these shape the forms and name what
// the answers mean. Nothing here reaches the server except the values the forms send.

/** The providers, in the order the forms offer them. */
export const MODEL_PROVIDERS = ['meta', 'anthropic', 'gemini'] as const;

export const PROVIDER_LABEL_KEYS: Record<ModelProvider, MessageKey> = {
  meta: 'aiModels.provider.meta',
  anthropic: 'aiModels.provider.anthropic',
  gemini: 'aiModels.provider.gemini',
};

/** The company that runs each provider's models, as the chat's notice names it. */
export const PROVIDER_COMPANY_KEYS: Record<ModelProvider, MessageKey> = {
  meta: 'assistant.company.meta',
  anthropic: 'assistant.company.anthropic',
  gemini: 'assistant.company.gemini',
};

/** The value of the assistant's connection choice that means "no connection": the assistant is off. */
export const NO_CONNECTION = 'none';

/** The efforts, from the lowest. Meta takes the first four, Gemini the first three; the Anthropic profile takes all five. */
export const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'] as const;

export const EFFORT_LABEL_KEYS: Record<Effort, MessageKey> = {
  low: 'aiModels.effort.low',
  medium: 'aiModels.effort.medium',
  high: 'aiModels.effort.high',
  xhigh: 'aiModels.effort.xhigh',
  max: 'aiModels.effort.max',
};

/**
 * The efforts the form offers for a provider (`Effort::accepted_by`). Without a connection every effort is offered, because the
 * server checks the effort only against a chosen provider.
 */
export function effortsFor(provider: ModelProvider | null): readonly Effort[] {
  switch (provider) {
    case 'meta':
      return EFFORTS.filter((effort) => effort !== 'max');
    case 'gemini':
      return EFFORTS.filter((effort) => effort !== 'xhigh' && effort !== 'max');
    default:
      return EFFORTS;
  }
}

/**
 * The effort a form keeps when its provider changes: the same one when the provider takes it, otherwise the highest it takes
 * (`Effort::for_provider`).
 */
export function effortFor(provider: ModelProvider | null, effort: Effort): Effort {
  const accepted = effortsFor(provider);
  return accepted.includes(effort) ? effort : (accepted.at(-1) ?? effort);
}

/**
 * True for a model that trains on the content it receives, by the server's rule (`ModelProvider::trains_on_content`): a Meta
 * model whose ID ends in `-contributor`, and every Gemini model (on Gemini's free tier Google uses what it receives to improve its
 * products, and the server cannot tell a free key from a paid one). Without a connection the server reads the model as a Meta
 * model, so this does too.
 */
export function trainsOnContent(provider: ModelProvider | null, model: string): boolean {
  switch (provider ?? 'meta') {
    case 'meta':
      return model.endsWith('-contributor');
    case 'gemini':
      return true;
    default:
      return false;
  }
}

/**
 * The models the milestone suggests for each provider (M6-assistant.md, "Providers" and "Gemini"). The connection test will read
 * the provider's own list; until then these are the suggestions. The first Meta model and the first Gemini model are the ones for
 * tests with invented data.
 */
export const SUGGESTED_MODELS: Record<ModelProvider, readonly string[]> = {
  meta: ['muse-spark-1.3-contributor', 'muse-ember-1.0', 'muse-spark-1.3'],
  anthropic: ['claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5'],
  gemini: ['gemini-3.8-flash', 'gemini-3.5-flash-lite'],
};

/** The model IDs the server accepts (`validation::model_id`): an ASCII letter or digit first, 120 characters at most. */
export const MODEL_ID_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,119}$/;

/**
 * The provider keys the server accepts (`validation::api_key`), after trimming: printable ASCII without a space, 8 to 512
 * characters. Every character is one byte, so the count of characters is the length of the text.
 */
export const API_KEY_PATTERN = /^[!-~]{8,512}$/;

/** The words of a connection test's answer, as the list shows the last one. */
export const TEST_RESULT_LABEL_KEYS: Record<TestResult, MessageKey> = {
  ok: 'aiModels.testResult.ok',
  invalid_key: 'aiModels.testResult.invalidKey',
  rate_limited: 'aiModels.testResult.rateLimited',
  unreachable: 'aiModels.testResult.unreachable',
  error: 'aiModels.testResult.error',
};

/** Why the assistant is off, as a sentence that follows "The assistant is off:". */
export const OFF_REASON_LABEL_KEYS: Record<OffReason, MessageKey> = {
  not_configured: 'aiModels.reason.notConfigured',
  model_missing: 'aiModels.reason.modelMissing',
  key_unreadable: 'aiModels.reason.keyUnreadable',
  address_refused: 'aiModels.reason.addressRefused',
  budget_off: 'aiModels.reason.budgetOff',
  budget_spent: 'aiModels.reason.budgetSpent',
};
