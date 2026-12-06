import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  addTaskComment,
  createTask,
  getTask,
  listTasks,
  updateTask,
  type TaskFilters,
} from '@/lib/api/tasks';
import { retryWhenUnreachable } from '@/lib/api/query';
import type { CreateTask, CreateTaskComment, UpdateTask } from '@/types/api';

// TanStack Query hooks of the tasks (`['tasks', filters]` and `['task', key]`). A task change moves the open-task
// counts of its project, the time summary of the task and the activity rows, so those are invalidated with it.

export function useTasks(filters: TaskFilters) {
  return useQuery({
    queryKey: ['tasks', filters],
    queryFn: () => listTasks(filters),
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
  });
}

export function useTask(key: string) {
  return useQuery({
    queryKey: ['task', key],
    queryFn: () => getTask(key),
    retry: retryWhenUnreachable,
  });
}

/** Invalidates everything a task change touches. */
function useInvalidateTaskData() {
  const queryClient = useQueryClient();
  return (key?: string) => {
    void queryClient.invalidateQueries({ queryKey: ['tasks'] });
    void queryClient.invalidateQueries({ queryKey: ['projects'] });
    // The project page holds one project under `['project', key]`: its open-task count moves with the tasks too.
    void queryClient.invalidateQueries({ queryKey: ['project'] });
    void queryClient.invalidateQueries({ queryKey: ['activity'] });
    void queryClient.invalidateQueries({ queryKey: ['time-entries'] });
    // The task report of the dashboard counts the tasks by status, overdue and over their estimate.
    void queryClient.invalidateQueries({ queryKey: ['reports'] });
    if (key) {
      void queryClient.invalidateQueries({ queryKey: ['task', key] });
    } else {
      void queryClient.invalidateQueries({ queryKey: ['task'] });
    }
  };
}

export function useCreateTask() {
  const invalidate = useInvalidateTaskData();
  return useMutation({
    mutationFn: (body: CreateTask) => createTask(body),
    onSuccess: () => invalidate(),
  });
}

export function useUpdateTask() {
  const invalidate = useInvalidateTaskData();
  return useMutation({
    mutationFn: ({ key, body }: { key: string; body: UpdateTask }) => updateTask(key, body),
    onSuccess: (_task, variables) => invalidate(variables.key),
  });
}

export function useAddTaskComment() {
  const invalidate = useInvalidateTaskData();
  return useMutation({
    mutationFn: ({ key, body }: { key: string; body: CreateTaskComment }) =>
      addTaskComment(key, body),
    onSuccess: (_comment, variables) => invalidate(variables.key),
  });
}
