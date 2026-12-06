import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  createClient,
  getClient,
  listClients,
  updateClient,
  type ClientFilters,
} from '@/lib/api/clients';
import { retryWhenUnreachable } from '@/lib/api/query';
import type { CreateClient, UpdateClient } from '@/types/api';

// TanStack Query hooks of the client organisations (`['clients', filters]` and `['clients', id]`).

export function useClients(filters: ClientFilters) {
  return useQuery({
    queryKey: ['clients', filters],
    queryFn: () => listClients(filters),
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
  });
}

export function useClient(id: string) {
  return useQuery({
    queryKey: ['clients', id],
    queryFn: () => getClient(id),
    retry: retryWhenUnreachable,
  });
}

export function useCreateClient() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateClient) => createClient(body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ['clients'] });
    },
  });
}

export function useUpdateClient() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, body }: { id: string; body: UpdateClient }) => updateClient(id, body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ['clients'] });
    },
  });
}
