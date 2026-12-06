'use client';

import { useState } from 'react';
import { TaskTable } from '@/components/tasks/task-table';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { Skeleton } from '@/components/ui/skeleton';
import { useDebouncedValue } from '@/hooks/use-debounced-value';
import { useTasks } from '@/hooks/use-tasks';
import { errorMessageKey } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { TASK_PRIORITY_LABEL_KEYS, TASK_STATUS_LABEL_KEYS } from '@/lib/labels';
import { TASK_PRIORITIES, TASK_STATUSES } from '@/lib/work';
import { isOneOf } from '@/lib/validation';
import type { TaskPriority, TaskStatus } from '@/types/api';

const ASSIGNEE_FILTERS = ['all', 'me', 'none'] as const;
type AssigneeFilter = (typeof ASSIGNEE_FILTERS)[number];

/** The list of a project: filters and sorting over the same tasks the board shows (docs/milestones/M2-work-and-mcp.md). */
export function TaskListView({ projectKey }: { projectKey: string }) {
  const t = useT();
  const [search, setSearch] = useState('');
  const [status, setStatus] = useState<'all' | TaskStatus>('all');
  const [priority, setPriority] = useState<'all' | TaskPriority>('all');
  const [assignee, setAssignee] = useState<AssigneeFilter>('all');
  const [sort, setSort] = useState('-updated_at');
  const query = useDebouncedValue(search.trim(), 300);

  const tasks = useTasks({
    project: projectKey,
    q: query === '' ? undefined : query,
    status: status === 'all' ? undefined : [status],
    priority: priority === 'all' ? undefined : priority,
    assignee: assignee === 'all' ? undefined : assignee,
    sort,
    limit: 200,
  });
  const items = tasks.data?.items ?? [];

  return (
    <div className="flex w-full flex-col gap-4">
      <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-end">
        <div className="flex flex-col gap-2 sm:w-64">
          <Label htmlFor="tasks-search">{t('filter.search')}</Label>
          <Input
            id="tasks-search"
            type="search"
            value={search}
            placeholder={t('tasks.searchPlaceholder')}
            onChange={(event) => setSearch(event.target.value)}
          />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="tasks-status">{t('common.status')}</Label>
          <Select
            value={status}
            onValueChange={(next) => {
              if (next === 'all' || isOneOf(TASK_STATUSES, next)) {
                setStatus(next);
              }
            }}
          >
            <SelectTrigger id="tasks-status" className="w-full sm:w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('filter.allStatuses')}</SelectItem>
              {TASK_STATUSES.map((item) => (
                <SelectItem key={item} value={item}>
                  {t(TASK_STATUS_LABEL_KEYS[item])}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="tasks-priority">{t('tasks.priorityLabel')}</Label>
          <Select
            value={priority}
            onValueChange={(next) => {
              if (next === 'all' || isOneOf(TASK_PRIORITIES, next)) {
                setPriority(next);
              }
            }}
          >
            <SelectTrigger id="tasks-priority" className="w-full sm:w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('filter.allPriorities')}</SelectItem>
              {TASK_PRIORITIES.map((item) => (
                <SelectItem key={item} value={item}>
                  {t(TASK_PRIORITY_LABEL_KEYS[item])}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="tasks-assignee">{t('tasks.assigneeLabel')}</Label>
          <Select
            value={assignee}
            onValueChange={(next) => {
              if (isOneOf(ASSIGNEE_FILTERS, next)) {
                setAssignee(next);
              }
            }}
          >
            <SelectTrigger id="tasks-assignee" className="w-full sm:w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('filter.anyone')}</SelectItem>
              <SelectItem value="me">{t('filter.me')}</SelectItem>
              <SelectItem value="none">{t('tasks.assigneeNone')}</SelectItem>
            </SelectContent>
          </Select>
        </div>
      </div>

      {tasks.isPending ? <Skeleton className="h-48 w-full" /> : null}
      {tasks.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {t(errorMessageKey(tasks.error))}
        </p>
      ) : null}
      {tasks.isSuccess && items.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('common.noResults')}</p>
      ) : null}
      {tasks.isSuccess && items.length > 0 ? (
        <TaskTable items={items} showProject={false} sort={sort} onSort={setSort} />
      ) : null}
      {tasks.isSuccess && tasks.data.total > items.length ? (
        <p className="text-sm text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: tasks.data.total })}
        </p>
      ) : null}
    </div>
  );
}
