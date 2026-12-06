'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { ConnectClaudeSection } from '@/components/settings/connect-claude-section';
import { useCurrentUser } from '@/lib/auth/auth-provider';

/**
 * `/settings/connect-claude/`: connecting Claude with a sign-in, the way that needs no token (milestone M5-C). Staff only; a client
 * user who opens this address goes to the profile.
 */
export default function ConnectClaudePage() {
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
  return <ConnectClaudeSection />;
}
