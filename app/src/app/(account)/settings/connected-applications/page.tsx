'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { ConnectedApplicationsPanel } from '@/components/settings/connected-applications-panel';
import { useCurrentUser } from '@/lib/auth/auth-provider';

/**
 * `/settings/connected-applications/`: the applications connected to the account, with Disconnect (milestone M5-C). Staff only; a
 * client user who opens this address goes to the profile.
 */
export default function ConnectedApplicationsPage() {
  const router = useRouter();
  const user = useCurrentUser();
  const isStaff = user.kind === 'staff';

  useEffect(() => {
    if (!isStaff) {
      router.replace('/settings/profile/');
    }
  }, [isStaff, router]);

  if (!isStaff) {
    return null;
  }
  return <ConnectedApplicationsPanel />;
}
