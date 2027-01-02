'use client';

import Link from 'next/link';
import { RowActionsMenu, type RowActions } from '@/components/common/row-actions';
import { Badge } from '@/components/ui/badge';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { useT } from '@/lib/i18n/i18n-provider';
import type { ProjectDto } from '@/types/api';

/** The address of the page of a project (`/projects/view/?key=WEB`). */
export function projectHref(key: string): string {
  return `/projects/view/?key=${encodeURIComponent(key)}`;
}

/** Projects in a table. The name opens the project; the row's actions sit in one menu. */
export function ProjectTable({
  items,
  actionsFor,
}: {
  items: ProjectDto[];
  /** The actions of each row. Without this function the table has no actions column. */
  actionsFor?: (project: ProjectDto) => RowActions;
}) {
  const t = useT();

  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{t('common.key')}</TableHead>
          <TableHead>{t('common.name')}</TableHead>
          <TableHead>{t('common.client')}</TableHead>
          <TableHead>{t('projects.columnOpen')}</TableHead>
          <TableHead>{t('common.status')}</TableHead>
          {actionsFor ? (
            <TableHead>
              <span className="sr-only">{t('common.actions')}</span>
            </TableHead>
          ) : null}
        </TableRow>
      </TableHeader>
      <TableBody>
        {items.map((project) => (
          <TableRow key={project.id}>
            <TableCell className="font-mono text-xs font-medium whitespace-nowrap">
              {project.key}
            </TableCell>
            <TableCell>
              <Link
                href={projectHref(project.key)}
                className="block max-w-72 truncate font-medium underline-offset-4 hover:underline"
                title={project.name}
              >
                {project.name}
              </Link>
            </TableCell>
            <TableCell>
              <span className="block max-w-48 truncate" title={project.client_name ?? undefined}>
                {project.client_name ?? t('projects.internal')}
              </span>
            </TableCell>
            <TableCell>{project.open_tasks}</TableCell>
            <TableCell>
              <Badge variant={project.is_archived ? 'outline' : 'secondary'}>
                {t(project.is_archived ? 'projects.archivedBadge' : 'common.active')}
              </Badge>
            </TableCell>
            {actionsFor ? (
              <TableCell>
                <RowActionsMenu actions={actionsFor(project)} name={project.name} />
              </TableCell>
            ) : null}
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}
