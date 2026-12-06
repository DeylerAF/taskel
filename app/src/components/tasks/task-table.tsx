'use client';

import { ArrowDown, ArrowUp, ArrowUpDown } from 'lucide-react';
import Link from 'next/link';
import { Badge } from '@/components/ui/badge';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { useTaskSheet } from '@/hooks/use-task-sheet';
import { formatDay, formatDuration } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { TASK_PRIORITY_LABEL_KEYS, TASK_STATUS_LABEL_KEYS } from '@/lib/labels';
import type { TaskDto } from '@/types/api';

/** The fields a list can sort by, as the server names them (docs/milestones/M2-work-and-mcp.md, API). */
export type TaskSortField =
  'key' | 'title' | 'status' | 'priority' | 'due_date' | 'estimate_minutes' | 'updated_at';

interface TaskTableProps {
  items: TaskDto[];
  /** Adds the project column (My tasks spans projects; a project's own list does not need it). */
  showProject: boolean;
  /** The current sort in the server's form: a field, with `-` before it for descending. */
  sort?: string;
  /** Makes the headers sort. Without it the headers are plain text. */
  onSort?: (sort: string) => void;
}

/**
 * Tasks in a table, one line to a row. The key and the title open the task's side sheet. A long title is cut short and
 * shows in full as a tooltip.
 */
export function TaskTable({ items, showProject, sort, onSort }: TaskTableProps) {
  const t = useT();
  const sheet = useTaskSheet();

  return (
    <Table>
      <TableHeader>
        <TableRow>
          <SortableHead field="key" label={t('common.key')} sort={sort} onSort={onSort} />
          <SortableHead field="title" label={t('common.title')} sort={sort} onSort={onSort} />
          {showProject ? <TableHead>{t('common.project')}</TableHead> : null}
          <SortableHead field="status" label={t('common.status')} sort={sort} onSort={onSort} />
          <SortableHead
            field="priority"
            label={t('tasks.priorityLabel')}
            sort={sort}
            onSort={onSort}
          />
          <TableHead>{t('tasks.assigneeLabel')}</TableHead>
          <SortableHead
            field="due_date"
            label={t('tasks.dueDateLabel')}
            sort={sort}
            onSort={onSort}
          />
          <SortableHead
            field="estimate_minutes"
            label={t('tasks.timeLabel')}
            sort={sort}
            onSort={onSort}
          />
        </TableRow>
      </TableHeader>
      <TableBody>
        {items.map((task) => (
          <TaskRow key={task.id} task={task} showProject={showProject} hrefFor={sheet.hrefFor} />
        ))}
      </TableBody>
    </Table>
  );
}

function TaskRow({
  task,
  showProject,
  hrefFor,
}: {
  task: TaskDto;
  showProject: boolean;
  hrefFor: (key: string) => string;
}) {
  const t = useT();
  const { locale } = useI18n();
  const href = hrefFor(task.key);

  return (
    <TableRow>
      <TableCell className="whitespace-nowrap">
        <Link
          href={href}
          className="font-mono text-xs font-medium underline-offset-4 hover:underline"
        >
          {task.key}
        </Link>
      </TableCell>
      <TableCell>
        <Link href={href} className="block max-w-72 truncate font-medium" title={task.title}>
          {task.title}
        </Link>
      </TableCell>
      {showProject ? (
        <TableCell>
          <span className="block max-w-40 truncate" title={task.project_name}>
            {task.project_name}
          </span>
        </TableCell>
      ) : null}
      <TableCell className="whitespace-nowrap">
        <Badge variant="outline">{t(TASK_STATUS_LABEL_KEYS[task.status])}</Badge>
      </TableCell>
      <TableCell className="whitespace-nowrap">
        {t(TASK_PRIORITY_LABEL_KEYS[task.priority])}
      </TableCell>
      <TableCell>
        <span className="block max-w-40 truncate" title={task.assignee_name ?? undefined}>
          {task.assignee_name ?? t('tasks.assigneeNone')}
        </span>
      </TableCell>
      <TableCell className="whitespace-nowrap">
        {task.due_date ? formatDay(task.due_date, locale) : t('tasks.noDue')}
      </TableCell>
      <TableCell className="whitespace-nowrap">
        {formatDuration(task.logged_minutes, t)}
        {task.estimate_minutes !== null ? ` / ${formatDuration(task.estimate_minutes, t)}` : ''}
      </TableCell>
    </TableRow>
  );
}

function SortableHead({
  field,
  label,
  sort,
  onSort,
}: {
  field: TaskSortField;
  label: string;
  sort?: string;
  onSort?: (sort: string) => void;
}) {
  if (!onSort) {
    return <TableHead>{label}</TableHead>;
  }
  const descending = sort?.startsWith('-') ?? false;
  const active = sort !== undefined && sort.replace(/^-/, '') === field;
  const Icon = !active ? ArrowUpDown : descending ? ArrowDown : ArrowUp;

  return (
    <TableHead aria-sort={active ? (descending ? 'descending' : 'ascending') : 'none'}>
      <button
        type="button"
        className="inline-flex items-center gap-1 font-medium whitespace-nowrap hover:text-foreground"
        onClick={() => onSort(active && !descending ? `-${field}` : field)}
      >
        {label}
        <Icon aria-hidden="true" className="size-3.5 text-muted-foreground" />
      </button>
    </TableHead>
  );
}
