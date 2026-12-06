'use client';

import { usePathname, useRouter, useSearchParams } from 'next/navigation';
import { useCallback } from 'react';

/** The search parameter that opens a task in the side sheet (docs/milestones/M2-work-and-mcp.md, App). */
export const TASK_PARAM = 'task';

/**
 * The side sheet of a task. Its address is the current page with `?task=KEY` added, so the sheet opens from any staff
 * page and a link to it can be shared. Callers render inside a `<Suspense>` boundary (static export).
 */
export function useTaskSheet() {
  const pathname = usePathname();
  const params = useSearchParams();
  const router = useRouter();

  const addressWith = useCallback(
    (next: URLSearchParams) => {
      const query = next.toString();
      return query === '' ? pathname : `${pathname}?${query}`;
    },
    [pathname],
  );

  /** The address of the current page with the sheet of `key` open. */
  const hrefFor = useCallback(
    (key: string) => {
      const next = new URLSearchParams(params.toString());
      next.set(TASK_PARAM, key);
      return addressWith(next);
    },
    [params, addressWith],
  );

  const open = useCallback(
    (key: string) => {
      const next = new URLSearchParams(params.toString());
      next.set(TASK_PARAM, key);
      router.push(addressWith(next), { scroll: false });
    },
    [params, addressWith, router],
  );

  /** Closes the sheet: the page stays, without the `task` parameter. */
  const close = useCallback(() => {
    const next = new URLSearchParams(params.toString());
    next.delete(TASK_PARAM);
    router.replace(addressWith(next), { scroll: false });
  }, [params, addressWith, router]);

  return { hrefFor, open, close };
}
