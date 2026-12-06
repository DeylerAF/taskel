'use client';

import { Suspense } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { TimesheetPanel } from '@/components/time/timesheet-panel';

/** `/time/`: the weekly timesheet of the caller, or of a team member (docs/milestones/M2-work-and-mcp.md, App). */
export default function TimePage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <TimesheetPanel />
    </Suspense>
  );
}
