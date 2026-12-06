'use client';

import { Suspense } from 'react';
import { StaffDashboard } from '@/components/dashboard/staff-dashboard';

/** `/dashboard/`: the home of staff, with the range and the filters of its figures in the address. */
export default function DashboardPage() {
  return (
    <Suspense fallback={null}>
      <StaffDashboard />
    </Suspense>
  );
}
