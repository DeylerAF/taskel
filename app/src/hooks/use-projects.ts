import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  createProject,
  getProject,
  listProjects,
  updateProject,
  type ProjectFilters,
} from '@/lib/api/projects';
import { retryWhenUnreachable } from '@/lib/api/query';
import type { CreateProject, UpdateProject } from '@/types/api';

// TanStack Query hooks of the projects (`['projects', filters]` and `['project', key]`). A change of a project also
// changes the open-task counts of the list, so the lists are invalidated with it.

/** The projects that match `filters`. `enabled` false waits, for a list that needs a choice first (a client's projects). */
export function useProjects(filters: ProjectFilters, enabled = true) {
  return useQuery({
    queryKey: ['projects', filters],
    queryFn: () => listProjects(filters),
    enabled,
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
  });
}

export function useProject(key: string) {
  return useQuery({
    queryKey: ['project', key],
    queryFn: () => getProject(key),
    retry: retryWhenUnreachable,
  });
}

/**
 * Reads one whole project on demand, for the edit dialog. The list rows cut the description, so the dialog must never open
 * with a row: it would send the cut text back on save. Shares the cache of `useProject`.
 */
export function useLoadProject() {
  const queryClient = useQueryClient();
  return (key: string) =>
    queryClient.fetchQuery({
      queryKey: ['project', key],
      queryFn: () => getProject(key),
      // Not the default stale time (5 s): the form must start from the text the server holds now.
      staleTime: 0,
      retry: retryWhenUnreachable,
    });
}

export function useCreateProject() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateProject) => createProject(body),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ['projects'] });
      void queryClient.invalidateQueries({ queryKey: ['activity'] });
    },
  });
}

export function useUpdateProject() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ key, body }: { key: string; body: UpdateProject }) => updateProject(key, body),
    onSuccess: (_project, variables) => {
      void queryClient.invalidateQueries({ queryKey: ['projects'] });
      void queryClient.invalidateQueries({ queryKey: ['project', variables.key] });
      void queryClient.invalidateQueries({ queryKey: ['activity'] });
    },
  });
}
