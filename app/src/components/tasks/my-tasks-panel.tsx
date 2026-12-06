'use client';

import { useState } from 'react';
import { PageHeader } from '@/components/common/page-header';
import { TaskTable } from '@/components/tasks/task-table';
import { Badge } from '@/components/ui/badge';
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
import { useProjects } from '@/hooks/use-projects';
import { useTasks } from '@/hooks/use-tasks';
import { errorMessageKey } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import {
  TASK_KIND_LABEL_KEYS,
  TASK_PRIORITY_LABEL_KEYS,
  TASK_STATUS_LABEL_KEYS,
} from '@/lib/labels';
import { OPEN_TASK_STATUSES, TASK_KINDS, TASK_PRIORITIES } from '@/lib/work';
import { isOneOf } from '@/lib/validation';
import type { TaskDto, TaskKind, TaskPriority } from '@/types/api';

/**
 * `/tasks/`: the open tasks of the caller, grouped by status, with filters (docs/milestones/M2-work-and-mcp.md, App). The
 * groups follow the workflow order; a group without tasks is left out.
 */
export function MyTasksPanel() {
  const t = useT();
  const [search, setSearch] = useState('');
  const [project, setProject] = useState('all');
  const [priority, setPriority] = useState<'all' | TaskPriority>('all');
  const [kind, setKind] = useState<'all' | TaskKind>('all');
  const query = useDebouncedValue(search.trim(), 300);

  const tasks = useTasks({
    assignee: 'me',
    status: [...OPEN_TASK_STATUSES],
    project: project === 'all' ? undefined : project,
    priority: priority === 'all' ? undefined : priority,
    kind: kind === 'all' ? undefined : kind,
    q: query === '' ? undefined : query,
    sort: '-updated_at',
    limit: 200,
  });
  const projects = useProjects({ archived: false, limit: 200 });
  const items = tasks.data?.items ?? [];
  const groups = OPEN_TASK_STATUSES.map((status) => ({
    status,
    items: items.filter((task: TaskDto) => task.status === status),
  })).filter((group) => group.items.length > 0);

  return (
    <div className="flex w-full flex-col gap-6">
      <PageHeader title={t('tasks.title')} description={t('tasks.description')} />

      <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-end">
        <div className="flex flex-col gap-2 sm:w-64">
          <Label htmlFor="my-tasks-search">{t('filter.search')}</Label>
          <Input
            id="my-tasks-search"
            type="search"
            value={search}
            placeholder={t('tasks.searchPlaceholder')}
            onChange={(event) => setSearch(event.target.value)}
          />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="my-tasks-project">{t('common.project')}</Label>
          <Select value={project} onValueChange={setProject}>
            <SelectTrigger id="my-tasks-project" className="w-full sm:w-52">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('filter.allProjects')}</SelectItem>
              {(projects.data?.items ?? []).map((item) => (
                <SelectItem key={item.id} value={item.key}>
                  {item.key} · {item.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="my-tasks-priority">{t('tasks.priorityLabel')}</Label>
          <Select
            value={priority}
            onValueChange={(next) => {
              if (next === 'all' || isOneOf(TASK_PRIORITIES, next)) {
                setPriority(next);
              }
            }}
          >
            <SelectTrigger id="my-tasks-priority" className="w-full sm:w-40">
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
          <Label htmlFor="my-tasks-kind">{t('common.type')}</Label>
          <Select
            value={kind}
            onValueChange={(next) => {
              if (next === 'all' || isOneOf(TASK_KINDS, next)) {
                setKind(next);
              }
            }}
          >
            <SelectTrigger id="my-tasks-kind" className="w-full sm:w-40">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('filter.allKinds')}</SelectItem>
              {TASK_KINDS.map((item) => (
                <SelectItem key={item} value={item}>
                  {t(TASK_KIND_LABEL_KEYS[item])}
                </SelectItem>
              ))}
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
      {tasks.isSuccess && groups.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('tasks.empty')}</p>
      ) : null}
      {groups.map((group) => (
        <section
          key={group.status}
          aria-labelledby={`group-${group.status}`}
          className="flex flex-col gap-2"
        >
          <h2
            id={`group-${group.status}`}
            className="flex items-center gap-2 text-sm font-semibold"
          >
            {t(TASK_STATUS_LABEL_KEYS[group.status])}
            <Badge variant="secondary">{group.items.length}</Badge>
          </h2>
          <TaskTable items={group.items} showProject />
        </section>
      ))}
      {tasks.isSuccess && tasks.data.total > items.length ? (
        <p className="text-sm text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: tasks.data.total })}
        </p>
      ) : null}
    </div>
  );
}
