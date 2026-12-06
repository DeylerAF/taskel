import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { createUser, inviteUser, listUsers, updateUser, type UserFilters } from '@/lib/api/users';
import { retryWhenUnreachable } from '@/lib/api/query';
import type { CreateUser, UpdateUser } from '@/types/api';

// TanStack Query hooks of the accounts (`['users', filters]`). Every change invalidates the users lists it can affect.

/** The accounts that match `filters`. `enabled` false waits, for a list that needs a choice first (a client's people). */
export function useUsers(filters: UserFilters, enabled = true) {
  return useQuery({
    queryKey: ['users', filters],
    queryFn: () => listUsers(filters),
    enabled,
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
  });
}

export function useCreateUser() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateUser) => createUser(body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ['users'] });
      // A new account changes the user count of its client too.
      void queryClient.invalidateQueries({ queryKey: ['clients'] });
    },
  });
}

export function useUpdateUser() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, body }: { id: string; body: UpdateUser }) => updateUser(id, body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ['users'] });
    },
  });
}

/** A link for an account changes no list, so nothing is invalidated. */
export function useInviteUser() {
  return useMutation({
    mutationFn: (id: string) => inviteUser(id),
  });
}
