'use client';

import Link from 'next/link';
import { useSearchParams } from 'next/navigation';
import { ArrowLeft } from 'lucide-react';
import { TaskDetail } from '@/components/tasks/task-detail';
import { useT } from '@/lib/i18n/i18n-provider';
import { normalizeTaskKey } from '@/lib/work';

/**
 * `/tasks/view/?key=WEB-12`: one task as its own page, with the same content as its side sheet
 * (docs/milestones/M2-work-and-mcp.md, App). Renders inside a `<Suspense>` boundary (static export).
 */
export function TaskPage() {
  const t = useT();
  const key = normalizeTaskKey(useSearchParams().get('key'));

  return (
    <div className="flex w-full max-w-4xl flex-col gap-6">
      <Link
        href="/tasks/"
        className="inline-flex w-fit items-center gap-1 text-sm text-muted-foreground transition-colors hover:text-foreground"
      >
        <ArrowLeft aria-hidden="true" className="size-4" />
        {t('tasks.backToMine')}
      </Link>
      {key ? (
        <TaskDetail key={key} taskKey={key} variant="page" />
      ) : (
        <p role="alert" className="text-sm text-destructive">
          {t('tasks.notFound')}
        </p>
      )}
    </div>
  );
}
