'use client';

import { usePathname, useRouter, useSearchParams } from 'next/navigation';
import { useCallback, useEffect, useMemo, useRef } from 'react';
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

  // The last query written and the address it was written over: a second change before the router
  // has applied the first one builds on the first, not on the stale address.
  const pending = useRef<{ from: string; written: string } | null>(null);
  // Once the address changes, the router has caught up (or the address moved elsewhere): forget it.
  useEffect(() => {
    pending.current = null;
  }, [params]);

  const update = useCallback(
    (patch: Partial<PortalTicketFilters>) => {
      const current = params.toString();
      const last = pending.current;
      const base = new URLSearchParams(
        last !== null && last.from === current ? last.written : current,
      );
      const next = portalTicketFiltersQuery({ ...readPortalTicketFilters(base), ...patch }, base);
      pending.current = { from: current, written: next };
      router.replace(next === '' ? pathname : `${pathname}?${next}`, { scroll: false });
    },
    [params, pathname, router],
  );

  return { filters, update: update as (patch: Partial<PortalTicketFilters>) => void };
}
