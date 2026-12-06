import { useQuery } from '@tanstack/react-query';
import { getAssistantStatus } from '@/lib/api/assistant';
import { retryWhenUnreachable } from '@/lib/api/query';
import type { AssistantStatusDto } from '@/types/api';

// TanStack Query hook of the chat's status (`['assistant', 'status']`, docs/milestones/M6-assistant.md, API). The chat asks the
// status again when the server says the assistant may no longer answer, so the page shows the plain form when it is not available.

/** The key of the status of the assistant for the caller. */
export const ASSISTANT_STATUS_KEY = ['assistant', 'status'] as const;

/** A spent share renews with the day: while it is spent, the status is asked again this often (milestone M5-0A, item 14). */
const SHARE_POLL_MS = 60_000;

/** Whether the status says that the caller's daily share of the assistant is spent. */
export function isShareSpent(status: AssistantStatusDto | undefined): boolean {
  return status?.available === false && status.reason === 'user_budget_spent';
}

/** Whether the assistant is available to the caller, and the provider and the limits the chat shows. */
export function useAssistantStatus() {
  return useQuery({
    queryKey: ASSISTANT_STATUS_KEY,
    queryFn: getAssistantStatus,
    retry: retryWhenUnreachable,
    refetchInterval: (query) => (isShareSpent(query.state.data) ? SHARE_POLL_MS : false),
  });
}
