'use client';

import type { ReactNode } from 'react';
import { RouteGuard } from '@/components/auth/route-guard';
import { AppShell } from '@/components/shell/app-shell';

/**
 * The frame of the pages that both kinds of user share (the settings). The shell is the one of the person's kind:
 * the sidebar for staff, the top navigation for clients. Both kinds use the same addresses.
 */
export default function AccountLayout({ children }: { children: ReactNode }) {
  return (
    <RouteGuard rule="any">
      <AppShell>{children}</AppShell>
    </RouteGuard>
  );
}
