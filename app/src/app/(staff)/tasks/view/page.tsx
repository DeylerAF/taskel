'use client';

import { Suspense } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { TaskPage } from '@/components/tasks/task-page';

/** `/tasks/view/?key=WEB-12`: one task on its own page. */
export default function TaskViewPage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <TaskPage />
    </Suspense>
  );
}
