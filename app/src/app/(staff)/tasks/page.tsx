'use client';

import { Suspense } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { MyTasksPanel } from '@/components/tasks/my-tasks-panel';

/** `/tasks/`: the open tasks of the caller, grouped by status (docs/milestones/M2-work-and-mcp.md, App). */
export default function MyTasksPage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <MyTasksPanel />
    </Suspense>
  );
}
