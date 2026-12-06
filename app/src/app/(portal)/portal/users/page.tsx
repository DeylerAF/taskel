'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { PortalUsersPanel } from '@/components/users/portal-users-panel';
import { useCurrentUser } from '@/lib/auth/auth-provider';

/**
 * `/portal/users/`: the people of the client, for its client administrators. A client user who opens this address goes
 * to the portal home.
 */
export default function PortalUsersPage() {
  const router = useRouter();
  const user = useCurrentUser();
  const isClientAdmin = user.role === 'client_admin';

  useEffect(() => {
    if (!isClientAdmin) {
      router.replace('/portal/');
    }
  }, [isClientAdmin, router]);

  if (!isClientAdmin) {
    return null;
  }
  return <PortalUsersPanel />;
}
