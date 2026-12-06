import type {
  AssistantDraft,
  AssistantSessionDto,
  AssistantSettingsDto,
  AssistantStatusDto,
  OpenAssistantSession,
  SendAssistantMessage,
  UpdateAssistantSettings,
} from '@/types/api';
import { api, apiStream } from './client';

// The `/api/v1/assistant` endpoints of the portal's chat (milestone M6-A, docs/milestones/M6-assistant.md, API) and the
// `/api/v1/admin/assistant` endpoints of the administration panel (M6-S). The chat is for client users with a session; the
// administration is for administrators with a session.

/** The settings, whether the assistant is on and why not, today's tokens and the operator's limits. */
export function getAssistantSettings(): Promise<AssistantSettingsDto> {
  return api<AssistantSettingsDto>('/api/v1/admin/assistant');
}

/** Saves the connection, the model, the effort and the training switch. `connection_id: null` switches the assistant off. */
export function saveAssistantSettings(
  body: UpdateAssistantSettings,
): Promise<AssistantSettingsDto> {
  return api<AssistantSettingsDto>('/api/v1/admin/assistant', { method: 'PUT', body });
}

/** Whether the assistant is available to the caller, with the provider and the limits the chat shows. */
export function getAssistantStatus(): Promise<AssistantStatusDto> {
  return api<AssistantStatusDto>('/api/v1/assistant/status');
}

/** Opens a conversation that starts from the draft of the form (`POST /assistant/sessions`). */
export function openAssistantSession(draft: AssistantDraft): Promise<AssistantSessionDto> {
  const body: OpenAssistantSession = { draft };
  return api<AssistantSessionDto>('/api/v1/assistant/sessions', { method: 'POST', body });
}

/** One conversation of the caller: its draft, its visible transcript and its counters. Another user's gets `not_found`. */
export function getAssistantSession(id: string): Promise<AssistantSessionDto> {
  return api<AssistantSessionDto>(`/api/v1/assistant/sessions/${encodeURIComponent(id)}`);
}

/**
 * One message of a conversation. The answer is a `text/event-stream`: the returned response is read as it arrives. Failures
 * before the stream starts (a refused message, a conflict, a limit) throw an `ApiError`.
 */
export function sendAssistantMessage(
  id: string,
  body: SendAssistantMessage,
  signal: AbortSignal,
): Promise<Response> {
  return apiStream(`/api/v1/assistant/sessions/${encodeURIComponent(id)}/messages`, {
    method: 'POST',
    body,
    signal,
    headers: { Accept: 'text/event-stream' },
  });
}
