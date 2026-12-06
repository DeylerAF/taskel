'use client';

import { Suspense } from 'react';
import { LoadingState } from '@/components/auth/session-states';
import { ProjectViewPage } from '@/components/projects/project-view';

/** `/projects/view/?key=WEB`: one project, its board and its list. */
export default function ProjectDetailPage() {
  return (
    <Suspense fallback={<LoadingState />}>
      <ProjectViewPage />
    </Suspense>
  );
}
