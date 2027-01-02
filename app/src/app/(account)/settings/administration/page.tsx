'use client';

import { useRouter } from 'next/navigation';
import { useEffect } from 'react';
import { ADMINISTRATION_SECTIONS } from '@/lib/administration';
import { useCan } from '@/lib/auth/auth-provider';

/** `/settings/administration/`: the area has no page of its own, so it opens the first section of the person. */
export default function AdministrationPage() {
  const router = useRouter();
  const can = useCan();
  const first = ADMINISTRATION_SECTIONS.find((section) => can(section.permission))?.href;

  useEffect(() => {
    if (first) {
      router.replace(first);
    }
  }, [first, router]);

  return null;
}
