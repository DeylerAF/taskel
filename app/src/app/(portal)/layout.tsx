'use client';

import type { ReactNode } from 'react';
import { RouteGuard } from '@/components/auth/route-guard';
import { AppShell } from '@/components/shell/app-shell';

/** The pages of client users. Staff go to their own home. */
export default function PortalLayout({ children }: { children: ReactNode }) {
  return (
    <RouteGuard rule="client">
      <AppShell>{children}</AppShell>
    </RouteGuard>
  );
}
