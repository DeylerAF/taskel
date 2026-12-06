import type { Translate } from '@/lib/i18n/i18n-provider';
import { errorMessageKey } from '@/lib/api/errors';

// The state of one report query as the dashboard shows it: the figures, whether the first answer is still on its way,
// whether the figures are an earlier range's (kept on screen while the new ones load), and the message of a failure.

/** The part of a query result that the dashboard reads. */
export type QueryLike<T> = {
  data: T | undefined;
  isPending: boolean;
  isPlaceholderData: boolean;
  error: Error | null;
};

/** One query as its section reads it. */
export type QueryView<T> = {
  data: T | undefined;
  loading: boolean;
  dimmed: boolean;
  error: string | null;
};

/** The view of a query: a failure is shown in the words of its code, and never in the server's English text. */
export function viewOf<T>(query: QueryLike<T>, t: Translate): QueryView<T> {
  return {
    data: query.data,
    loading: query.isPending,
    dimmed: query.isPlaceholderData,
    error: query.error ? t(errorMessageKey(query.error)) : null,
  };
}
