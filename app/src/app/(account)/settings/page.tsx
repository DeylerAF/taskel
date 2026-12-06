'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';

/** `/settings/` has no page of its own: it opens the profile. */
export default function SettingsPage() {
  const router = useRouter();

  useEffect(() => {
    router.replace('/settings/profile/');
  }, [router]);

  return null;
}
