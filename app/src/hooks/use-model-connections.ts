import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  listModelConnections,
  removeModelConnection,
  testModelConnection,
} from '@/lib/api/model-connections';
import { retryWhenUnreachable } from '@/lib/api/query';
import { ASSISTANT_SETTINGS_KEY, MODEL_CONNECTIONS_KEY } from './model-query-keys';

// TanStack Query hooks of the model connections. The list never carries a key. A change of a connection can change the
// assistant's settings too (the one it uses is marked), so both lists are refreshed together.

export function useModelConnections() {
  return useQuery({
    queryKey: MODEL_CONNECTIONS_KEY,
    queryFn: listModelConnections,
    retry: retryWhenUnreachable,
  });
}

/**
 * Refreshes the connections and the assistant's settings, and resolves when the refresh is done. Used after a change that
 * sends a key: those calls are plain requests (see `lib/api/model-connections.ts`), so they refresh by hand.
 */
export function useRefreshModelSettings() {
  const queryClient = useQueryClient();
  return useCallback(
    () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: MODEL_CONNECTIONS_KEY }),
        queryClient.invalidateQueries({ queryKey: ASSISTANT_SETTINGS_KEY }),
      ]).then(() => undefined),
    [queryClient],
  );
}

/**
 * Tests a connection against its provider. The test is kept as the connection's last result, so the list is refreshed when it
 * is done; the models that the test lists are the caller's to keep (the panel offers them as suggestions).
 */
export function useTestModelConnection() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => testModelConnection(id),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: MODEL_CONNECTIONS_KEY }),
  });
}

/** Removes a connection that the assistant does not use. The server answers `conflict` otherwise. */
export function useRemoveModelConnection() {
  const refresh = useRefreshModelSettings();
  return useMutation({
    mutationFn: (id: string) => removeModelConnection(id),
    onSuccess: () => refresh(),
  });
}
