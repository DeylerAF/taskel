'use client';

import { Suspense, type ReactNode } from 'react';
import { RouteGuard } from '@/components/auth/route-guard';
import { AppShell } from '@/components/shell/app-shell';
import { TaskSheetHost } from '@/components/tasks/task-sheet';

/**
 * The pages of staff (administrators and members). Client users go to their own home. A task opened from any page
 * (`?task=KEY`) shows in a side sheet over that page.
 */
export default function StaffLayout({ children }: { children: ReactNode }) {
  return (
    <RouteGuard rule="staff">
      <AppShell>
        <Suspense fallback={null}>
          <TaskSheetHost />
        </Suspense>
        {children}
      </AppShell>
    </RouteGuard>
  );
}
