import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { retryWhenUnreachable } from '@/lib/api/query';
import { listAgents, revokeAgentToken, updateAgent } from '@/lib/api/agents';
import type { UpdateAgent } from '@/types/api';

// TanStack Query hooks of the agents (`['agents']`). Creating an agent or giving it a token is not a mutation here: the answer
// holds the token, and a mutation would keep it in the cache (see `agent-form.tsx` and `agents-panel.tsx`).

export const AGENTS_KEY = ['agents'] as const;

export function useAgents() {
  return useQuery({ queryKey: AGENTS_KEY, queryFn: listAgents, retry: retryWhenUnreachable });
}

/** A change of an agent also changes the lists of people, where an agent is chosen as an assignee. */
export function useUpdateAgent() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, body }: { id: string; body: UpdateAgent }) => updateAgent(id, body),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: AGENTS_KEY });
      await queryClient.invalidateQueries({ queryKey: ['users'] });
    },
  });
}

export function useRevokeAgentToken() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => revokeAgentToken(id),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: AGENTS_KEY }),
  });
}
