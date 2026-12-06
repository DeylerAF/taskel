'use client';

import { useSearchParams } from 'next/navigation';
import { TaskDetail } from '@/components/tasks/task-detail';
import { Sheet, SheetContent, SheetHeader, SheetTitle } from '@/components/ui/sheet';
import { TASK_PARAM, useTaskSheet } from '@/hooks/use-task-sheet';
import { useT } from '@/lib/i18n/i18n-provider';
import { normalizeTaskKey } from '@/lib/work';

/**
 * The side sheet of a task, open while the address has `?task=KEY` (docs/milestones/M2-work-and-mcp.md, App). It is
 * mounted once in the staff layout, so it opens from every staff page. Closing it removes the parameter. Renders inside
 * a `<Suspense>` boundary (static export).
 */
export function TaskSheetHost() {
  const t = useT();
  const params = useSearchParams();
  const sheet = useTaskSheet();
  const key = normalizeTaskKey(params.get(TASK_PARAM));

  return (
    <Sheet
      open={key !== null}
      onOpenChange={(open) => {
        if (!open) {
          sheet.close();
        }
      }}
    >
      <SheetContent aria-describedby={undefined}>
        {key ? (
          <>
            <SheetHeader>
              <SheetTitle className="sr-only">{t('tasks.sheetTitle', { key })}</SheetTitle>
            </SheetHeader>
            <TaskDetail key={key} taskKey={key} variant="sheet" />
          </>
        ) : null}
      </SheetContent>
    </Sheet>
  );
}
