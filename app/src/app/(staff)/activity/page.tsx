'use client';

import { Suspense } from 'react';
import { ActivityPanel } from '@/components/activity/activity-panel';
import { LoadingState } from '@/components/auth/session-states';

/** `/activity/`: the activity feed of the staff (docs/milestones/M2-work-and-mcp.md, App). */
export default function ActivityPage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <ActivityPanel />
    </Suspense>
  );
}
