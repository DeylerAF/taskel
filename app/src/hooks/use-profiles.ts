import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { createProfile, deleteProfile, listProfiles, updateProfile } from '@/lib/api/profiles';
import { retryWhenUnreachable } from '@/lib/api/query';
import type { CreateProfile, UpdateProfile } from '@/types/api';

// TanStack Query hooks of the profiles (`['profiles']`). The accounts show the name of their profile, so a change reads them again.

const PROFILES_KEY = ['profiles'] as const;

/** `enabled` false for a person who does not manage the team: the server answers `forbidden`. */
export function useProfiles(enabled = true) {
  return useQuery({
    queryKey: PROFILES_KEY,
    queryFn: listProfiles,
    enabled,
    retry: retryWhenUnreachable,
  });
}

function useProfileChange<Input, Output>(change: (input: Input) => Promise<Output>) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: change,
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: PROFILES_KEY });
      await queryClient.invalidateQueries({ queryKey: ['users'] });
    },
  });
}

export function useSaveProfile() {
  return useProfileChange(
    ({ id, body }: { id: string | null; body: CreateProfile & UpdateProfile }) =>
      id === null ? createProfile(body) : updateProfile(id, body),
  );
}

export function useDeleteProfile() {
  return useProfileChange((id: string) => deleteProfile(id));
}
