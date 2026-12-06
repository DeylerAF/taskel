import type { MessageKey } from '@/lib/i18n/i18n-provider';
import { ApiError } from './client';

/**
 * Message keys by the error code of the API (docs/SPEC.md section 3). The server texts are English
 * and are never shown: the code picks the sentence, in the language of the person.
 */
const CODE_MESSAGES: Record<string, MessageKey> = {
  unauthorized: 'errors.unauthorized',
  forbidden: 'errors.forbidden',
  not_found: 'errors.notFound',
  conflict: 'errors.conflict',
  validation: 'errors.validation',
  payload_too_large: 'errors.payloadTooLarge',
  rate_limited: 'errors.rateLimited',
  internal: 'errors.internal',
  unreachable: 'errors.unreachable',
  invalid_response: 'errors.invalidResponse',
};

/** The message key that describes a failed request to the person. */
export function errorMessageKey(error: unknown): MessageKey {
  if (error instanceof ApiError) {
    return CODE_MESSAGES[error.code] ?? 'errors.generic';
  }
  return 'errors.generic';
}

/**
 * The message key of a failed request, with a sentence of its own for some codes. A `conflict` means something different
 * on a user save, an invitation or a client's identifier, so the caller names the sentence it wants for each one.
 */
export function errorMessageKeyWith(
  error: unknown,
  overrides: Partial<Record<string, MessageKey>>,
): MessageKey {
  if (error instanceof ApiError) {
    const override = overrides[error.code];
    if (override) {
      return override;
    }
  }
  return errorMessageKey(error);
}
