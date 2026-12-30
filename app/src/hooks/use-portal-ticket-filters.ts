'use client';

import { usePathname, useRouter, useSearchParams } from 'next/navigation';
import { useCallback, useMemo } from 'react';
import {
  portalTicketFiltersQuery,
  readPortalTicketFilters,
  type PortalTicketFilters,
} from '@/lib/tickets';

/** The list's filters and the function that changes them through the address, without a new history entry. */
export function usePortalTicketFilters() {
  const pathname = usePathname();
  const params = useSearchParams();
  const router = useRouter();
  const filters = useMemo(
    () => readPortalTicketFilters(new URLSearchParams(params.toString())),
    [params],
  );

  const update = useCallback(
    (patch: Partial<PortalTicketFilters>) => {
      const base = new URLSearchParams(params.toString());
      const next = portalTicketFiltersQuery({ ...readPortalTicketFilters(base), ...patch }, base);
      router.replace(next === '' ? pathname : `${pathname}?${next}`, { scroll: false });
    },
    [params, pathname, router],
  );

  return { filters, update: update as (patch: Partial<PortalTicketFilters>) => void };
}
