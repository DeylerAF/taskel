'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { TokensPanel } from '@/components/settings/tokens-panel';
import { useCurrentUser } from '@/lib/auth/auth-provider';

/** `/settings/tokens/`: personal tokens, for staff only. A client user who opens this address goes to the profile. */
export default function TokensPage() {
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
  return <TokensPanel />;
}
