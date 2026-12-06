'use client';

import { useMemo, useState } from 'react';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Skeleton } from '@/components/ui/skeleton';
import { useDebouncedValue } from '@/hooks/use-debounced-value';
import { useProjects } from '@/hooks/use-projects';
import { useTasks } from '@/hooks/use-tasks';
import { errorMessageKey } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { TASK_STATUS_LABEL_KEYS } from '@/lib/labels';
import { OPEN_TASK_STATUSES } from '@/lib/work';
import type { TaskDto } from '@/types/api';

/** The most tasks the picker lists at once. A longer result says so, and more typing narrows it. */
const PICKER_LIMIT = 20;

interface TaskPickerProps {
  /** Prefix of the element ids, so two pickers on one screen never share an id. */
  idPrefix: string;
  disabled?: boolean;
  onPick: (task: TaskDto) => void;
}

/**
 * Picks one task. With no text, the caller's own open tasks come first. With text, every task whose key or title matches,
 * whatever its status: time is often logged on a task after it was closed, and a typed key should find it. Tasks of
 * archived projects are left out, because the server takes no new time on them.
 */
export function TaskPicker({ idPrefix, disabled = false, onPick }: TaskPickerProps) {
  const t = useT();
  const [search, setSearch] = useState('');
  const query = useDebouncedValue(search.trim(), 300);
  const searching = query !== '';

  const tasks = useTasks({
    q: searching ? query : undefined,
    assignee: searching ? undefined : 'me',
    status: searching ? undefined : [...OPEN_TASK_STATUSES],
    sort: '-updated_at',
    limit: PICKER_LIMIT,
  });
  const projects = useProjects({ archived: false, limit: 200 });

  const activeProjects = useMemo(
    () => new Set((projects.data?.items ?? []).map((project) => project.key)),
    [projects.data],
  );
  const items = (tasks.data?.items ?? []).filter((task) => activeProjects.has(task.project_key));
  const truncated = tasks.data !== undefined && tasks.data.total > tasks.data.items.length;
  // While the text is still being typed, or the rows belong to the previous search, no row is offered: a click must
  // never pick a task that the text no longer matches.
  const settling =
    search.trim() !== query || tasks.isPending || tasks.isPlaceholderData || projects.isPending;
  const searchId = `${idPrefix}-search`;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-col gap-2">
        <Label htmlFor={searchId}>{t('picker.search')}</Label>
        <Input
          id={searchId}
          type="search"
          autoComplete="off"
          disabled={disabled}
          placeholder={t('tasks.searchPlaceholder')}
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
      </div>
      <p className="text-xs text-muted-foreground">
        {searching ? t('picker.matching') : t('picker.mine')}
      </p>

      {settling && !tasks.isError ? <Skeleton className="h-32 w-full" /> : null}
      {tasks.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {t(errorMessageKey(tasks.error))}
        </p>
      ) : null}
      {!settling && tasks.isSuccess && items.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {searching ? t('picker.emptySearch') : t('picker.emptyMine')}
        </p>
      ) : null}
      {!settling && tasks.isSuccess && items.length > 0 ? (
        <ul
          aria-label={t('picker.results')}
          className="flex max-h-72 flex-col overflow-y-auto rounded-md border border-border"
        >
          {items.map((task) => (
            <li key={task.id} className="border-b border-border last:border-b-0">
              <button
                type="button"
                disabled={disabled}
                onClick={() => onPick(task)}
                className="flex w-full min-w-0 items-center gap-3 px-3 py-2 text-left text-sm transition-colors hover:bg-muted focus-visible:bg-muted focus-visible:outline-none disabled:pointer-events-none disabled:opacity-50"
              >
                <span className="shrink-0 font-mono text-xs font-medium">{task.key}</span>
                <span className="min-w-0 flex-1 truncate">{task.title}</span>
                <span className="hidden shrink-0 text-xs text-muted-foreground sm:inline">
                  {t(TASK_STATUS_LABEL_KEYS[task.status])}
                  {' · '}
                  {task.project_name}
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      {!settling && tasks.isSuccess && truncated ? (
        <p className="text-xs text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: tasks.data.total })}
        </p>
      ) : null}
    </div>
  );
}
