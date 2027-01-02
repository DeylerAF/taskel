'use client';

import { ArrowLeft, LayoutGrid, List, Pencil, Plus } from 'lucide-react';
import Link from 'next/link';
import { useSearchParams } from 'next/navigation';
import { useState } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { MarkdownText } from '@/components/common/markdown-text';
import { PageHeader } from '@/components/common/page-header';
import { ProjectDialog } from '@/components/projects/project-dialog';
import { TaskBoard } from '@/components/tasks/task-board';
import { TaskFormDialog } from '@/components/tasks/task-form-dialog';
import { TaskListView } from '@/components/tasks/task-list-view';
import { Button } from '@/components/ui/button';
import { Skeleton } from '@/components/ui/skeleton';
import { useProject } from '@/hooks/use-projects';
import { useTasks } from '@/hooks/use-tasks';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import { normalizeProjectKey } from '@/lib/work';

type ViewMode = 'board' | 'list';

/**
 * `/projects/view/?key=WEB`: one project with its tasks, as a board (one column per status) or as a list
 * (docs/milestones/M2-work-and-mcp.md, App). An archived project shows its tasks but takes no new ones.
 */
export function ProjectView({ projectKey }: { projectKey: string }) {
  const t = useT();
  const project = useProject(projectKey);
  const can = useCan();
  const [mode, setMode] = useState<ViewMode>('board');
  const [creatingTask, setCreatingTask] = useState(false);
  const [editing, setEditing] = useState(false);

  if (project.isError) {
    const notFound = project.error instanceof ApiError && project.error.code === 'not_found';
    return (
      <div className="flex w-full flex-col gap-4">
        <BackLink />
        <p role="alert" className="text-sm text-destructive">
          {t(notFound ? 'projects.notFound' : errorMessageKey(project.error))}
        </p>
      </div>
    );
  }
  const current = project.data;
  if (!current) {
    return <LoadingState />;
  }

  return (
    <div className="flex w-full min-w-0 flex-col gap-6">
      <BackLink />
      <PageHeader
        title={current.name}
        description={t(current.open_tasks === 1 ? 'projects.summaryOne' : 'projects.summary', {
          key: current.key,
          client: current.client_name ?? t('projects.internal'),
          open: current.open_tasks,
        })}
        actions={
          <>
            {can('projects_manage') ? (
              <Button variant="outline" size="sm" onClick={() => setEditing(true)}>
                <Pencil aria-hidden="true" />
                {t('projects.edit')}
              </Button>
            ) : null}
            {can('tasks_work') ? (
              <Button
                size="sm"
                disabled={current.is_archived}
                onClick={() => setCreatingTask(true)}
              >
                <Plus aria-hidden="true" />
                {t('tasks.new')}
              </Button>
            ) : null}
          </>
        }
      />

      <p className="text-sm text-muted-foreground">
        {t('projects.lead')}: {current.lead_name ?? t('projects.leadNone')}
      </p>
      {current.is_archived ? (
        <p className="text-sm text-muted-foreground">{t('projects.archivedNotice')}</p>
      ) : null}
      {current.description.trim() === '' ? null : (
        <MarkdownText text={current.description} className="text-sm" />
      )}

      <div role="group" aria-label={t('projects.viewMode')} className="flex flex-wrap gap-2">
        <Button
          variant={mode === 'board' ? 'default' : 'outline'}
          size="sm"
          aria-pressed={mode === 'board'}
          onClick={() => setMode('board')}
        >
          <LayoutGrid aria-hidden="true" />
          {t('projects.viewBoard')}
        </Button>
        <Button
          variant={mode === 'list' ? 'default' : 'outline'}
          size="sm"
          aria-pressed={mode === 'list'}
          onClick={() => setMode('list')}
        >
          <List aria-hidden="true" />
          {t('projects.viewList')}
        </Button>
      </div>

      {mode === 'board' ? (
        <BoardView projectKey={current.key} locked={current.is_archived || !can('tasks_work')} />
      ) : (
        <TaskListView projectKey={current.key} />
      )}

      <TaskFormDialog projectKey={current.key} open={creatingTask} onOpenChange={setCreatingTask} />
      <ProjectDialog open={editing} onOpenChange={(open) => setEditing(open)} project={current} />
    </div>
  );
}

function BoardView({ projectKey, locked }: { projectKey: string; locked: boolean }) {
  const t = useT();
  const tasks = useTasks({ project: projectKey, sort: '-updated_at', limit: 200 });

  if (tasks.isPending) {
    return <Skeleton className="h-96 w-full" />;
  }
  if (tasks.isError) {
    return (
      <p role="alert" className="text-sm text-destructive">
        {t(errorMessageKey(tasks.error))}
      </p>
    );
  }
  const items = tasks.data.items;

  return (
    <div className="flex min-w-0 flex-col gap-3">
      <TaskBoard projectKey={projectKey} tasks={items} locked={locked} />
      {tasks.data.total > items.length ? (
        <p className="text-sm text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: tasks.data.total })}
        </p>
      ) : null}
    </div>
  );
}

function BackLink() {
  const t = useT();
  return (
    <Link
      href="/projects/"
      className="inline-flex w-fit items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
    >
      <ArrowLeft aria-hidden="true" className="size-4" />
      {t('projects.back')}
    </Link>
  );
}

/** The page of one project: the key comes from the address. Renders inside a `<Suspense>` boundary. */
export function ProjectViewPage() {
  const t = useT();
  const key = normalizeProjectKey(useSearchParams().get('key'));

  if (!key) {
    return (
      <p role="alert" className="text-sm text-destructive">
        {t('projects.notFound')}
      </p>
    );
  }
  return <ProjectView key={key} projectKey={key} />;
}
