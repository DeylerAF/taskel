'use client';

import { Plus } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { PageHeader } from '@/components/common/page-header';
import { ProjectDialog } from '@/components/projects/project-dialog';
import { ProjectTable } from '@/components/projects/project-table';
import { Button } from '@/components/ui/button';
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
import { useLoadProject, useProjects } from '@/hooks/use-projects';
import { errorMessageKey } from '@/lib/api/errors';
import { useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import { isOneOf } from '@/lib/validation';
import type { RowActions } from '@/components/common/row-actions';
import type { ProjectDto } from '@/types/api';

const ARCHIVE_FILTERS = ['all', 'active', 'archived'] as const;
type ArchiveFilter = (typeof ARCHIVE_FILTERS)[number];

/** `/projects/`: the projects of the company. Whoever manages projects creates and edits them (docs/permissions.md). */
export function ProjectsPanel() {
  const t = useT();
  const canManage = useCan()('projects_manage');
  const [search, setSearch] = useState('');
  const [archive, setArchive] = useState<ArchiveFilter>('all');
  const query = useDebouncedValue(search.trim(), 300);
  const projects = useProjects({
    q: query === '' ? undefined : query,
    archived: archive === 'all' ? undefined : archive === 'archived',
    limit: 200,
  });

  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<ProjectDto | null>(null);
  const loadProject = useLoadProject();

  // A project is changed in its dialog: the row menu offers the edit only. The dialog opens with the whole project, read
  // here, because the rows cut the description.
  const edit = (key: string) => {
    void loadProject(key).then(setEditing, (error: unknown) => {
      toast.error(t(errorMessageKey(error)));
    });
  };
  const actionsFor = canManage
    ? (project: ProjectDto): RowActions => ({ onEdit: () => edit(project.key) })
    : undefined;

  const items = projects.data?.items ?? [];

  return (
    <div className="flex w-full flex-col gap-6">
      <PageHeader
        title={t('projects.title')}
        description={t('projects.description')}
        actions={
          canManage ? (
            <Button onClick={() => setCreating(true)}>
              <Plus aria-hidden="true" />
              {t('projects.new')}
            </Button>
          ) : undefined
        }
      />
      {canManage ? null : (
        <p className="text-sm text-muted-foreground">{t('projects.readOnlyHint')}</p>
      )}

      <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-end">
        <div className="flex flex-col gap-2 sm:w-72">
          <Label htmlFor="projects-search">{t('filter.search')}</Label>
          <Input
            id="projects-search"
            type="search"
            value={search}
            placeholder={t('projects.searchPlaceholder')}
            onChange={(event) => setSearch(event.target.value)}
          />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="projects-archive">{t('common.status')}</Label>
          <Select
            value={archive}
            onValueChange={(next) => {
              if (isOneOf(ARCHIVE_FILTERS, next)) {
                setArchive(next);
              }
            }}
          >
            <SelectTrigger id="projects-archive" className="w-full sm:w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('filter.all')}</SelectItem>
              <SelectItem value="active">{t('projects.filterActive')}</SelectItem>
              <SelectItem value="archived">{t('projects.filterArchived')}</SelectItem>
            </SelectContent>
          </Select>
        </div>
      </div>

      {projects.isPending ? <Skeleton className="h-48 w-full" /> : null}
      {projects.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {t(errorMessageKey(projects.error))}
        </p>
      ) : null}
      {projects.isSuccess && items.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('common.noResults')}</p>
      ) : null}
      {projects.isSuccess && items.length > 0 ? (
        <ProjectTable items={items} actionsFor={actionsFor} />
      ) : null}
      {projects.isSuccess && projects.data.total > items.length ? (
        <p className="text-sm text-muted-foreground">
          {t('common.limitNotice', { shown: items.length, total: projects.data.total })}
        </p>
      ) : null}

      <ProjectDialog open={creating} onOpenChange={setCreating} project={null} />
      <ProjectDialog
        open={editing !== null}
        onOpenChange={(open) => {
          if (!open) {
            setEditing(null);
          }
        }}
        project={editing}
      />
    </div>
  );
}
