import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  createTimeEntry,
  deleteTimeEntry,
  getTimer,
  listTimeEntries,
  startTimer,
  stopTimer,
  updateTimeEntry,
  type TimeFilters,
} from '@/lib/api/time';
import { retryWhenUnreachable } from '@/lib/api/query';
import type { CreateTimeEntry, StartTimer, StopTimer, UpdateTimeEntry } from '@/types/api';

// TanStack Query hooks of the timer and the time entries (`['timer']`, `['time-entries', filters]`). A change of time
// moves the task summaries, the project totals and the activity rows as well.

/** How often the top bar asks for the timer while the page is visible (M3-0). */
const TIMER_POLL_MS = 60_000;

/**
 * The caller's running timer, for the top bar. It is asked again when the window regains focus and once a minute, so a timer
 * that another device or Claude started shows up here (milestone M3-0). The app's default leaves focus refetches off.
 */
export function useTimer() {
  return useQuery({
    queryKey: ['timer'],
    queryFn: getTimer,
    retry: retryWhenUnreachable,
    refetchOnWindowFocus: 'always',
    refetchInterval: TIMER_POLL_MS,
  });
}

export function useTimeEntries(filters: TimeFilters) {
  return useQuery({
    queryKey: ['time-entries', filters],
    queryFn: () => listTimeEntries(filters),
    // The week before stays on screen while the next one loads.
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
  });
}

/** Invalidates everything a change of time touches. */
function useInvalidateTimeData() {
  const queryClient = useQueryClient();
  return () => {
    void queryClient.invalidateQueries({ queryKey: ['timer'] });
    void queryClient.invalidateQueries({ queryKey: ['time-entries'] });
    void queryClient.invalidateQueries({ queryKey: ['task'] });
    void queryClient.invalidateQueries({ queryKey: ['tasks'] });
    void queryClient.invalidateQueries({ queryKey: ['projects'] });
    void queryClient.invalidateQueries({ queryKey: ['activity'] });
    // The dashboard's time figures and charts (`['reports']`) move with every entry.
    void queryClient.invalidateQueries({ queryKey: ['reports'] });
  };
}

export function useStartTimer() {
  const invalidate = useInvalidateTimeData();
  return useMutation({
    mutationFn: (body: StartTimer) => startTimer(body),
    onSuccess: () => invalidate(),
  });
}

export function useStopTimer() {
  const invalidate = useInvalidateTimeData();
  return useMutation({
    mutationFn: (body: StopTimer) => stopTimer(body),
    onSuccess: () => invalidate(),
  });
}

export function useLogTime() {
  const invalidate = useInvalidateTimeData();
  return useMutation({
    mutationFn: (body: CreateTimeEntry) => createTimeEntry(body),
    onSuccess: () => invalidate(),
  });
}

export function useUpdateTimeEntry() {
  const invalidate = useInvalidateTimeData();
  return useMutation({
    mutationFn: ({ id, body }: { id: string; body: UpdateTimeEntry }) => updateTimeEntry(id, body),
    onSuccess: () => invalidate(),
  });
}

export function useDeleteTimeEntry() {
  const invalidate = useInvalidateTimeData();
  return useMutation({
    mutationFn: (id: string) => deleteTimeEntry(id),
    onSuccess: () => invalidate(),
  });
}
