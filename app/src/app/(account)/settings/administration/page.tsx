'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { useCurrentUser } from '@/lib/auth/auth-provider';

/** `/settings/administration/`: the area has no page of its own, so an administrator opens its first section. */
export default function AdministrationPage() {
  const router = useRouter();
  const user = useCurrentUser();
  const isAdmin = user.role === 'admin';

  useEffect(() => {
    if (isAdmin) {
      router.replace('/settings/administration/ai-models/');
    }
  }, [isAdmin, router]);

  return null;
}
