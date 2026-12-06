import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { getAssistantSettings, saveAssistantSettings } from '@/lib/api/assistant';
import { retryWhenUnreachable } from '@/lib/api/query';
import type { UpdateAssistantSettings } from '@/types/api';
import { ASSISTANT_SETTINGS_KEY, META_KEY, MODEL_CONNECTIONS_KEY } from './model-query-keys';

// TanStack Query hooks of the assistant's settings (`['assistant-settings']`). The body of a save holds no key, so the save is
// an ordinary mutation.

export function useAssistantSettings() {
  return useQuery({
    queryKey: ASSISTANT_SETTINGS_KEY,
    queryFn: getAssistantSettings,
    retry: retryWhenUnreachable,
  });
}

/**
 * Saves the assistant's settings. The answer replaces the cached settings; the connections (their "in use" mark) and the
 * server's description (`assistant_enabled`) are refreshed too.
 */
export function useSaveAssistantSettings() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: UpdateAssistantSettings) => saveAssistantSettings(body),
    onSuccess: (saved) => {
      queryClient.setQueryData(ASSISTANT_SETTINGS_KEY, saved);
      void queryClient.invalidateQueries({ queryKey: MODEL_CONNECTIONS_KEY });
      void queryClient.invalidateQueries({ queryKey: META_KEY });
    },
  });
}
