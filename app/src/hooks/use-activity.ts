import { useInfiniteQuery } from '@tanstack/react-query';
import { listActivity, type ActivityFilters } from '@/lib/api/activity';
import { retryWhenUnreachable } from '@/lib/api/query';

/** Rows per page of the activity feed. The server caps a page at 200 rows. */
export const ACTIVITY_PAGE_SIZE = 50;

/**
 * The activity feed, one page at a time (`['activity', filters]`). The next page starts after the rows already shown,
 * with the offset the server counts from.
 */
export function useActivity(filters: Omit<ActivityFilters, 'limit' | 'offset'>) {
  return useInfiniteQuery({
    queryKey: ['activity', filters],
    queryFn: ({ pageParam }) =>
      listActivity({ ...filters, limit: ACTIVITY_PAGE_SIZE, offset: pageParam }),
    initialPageParam: 0,
    getNextPageParam: (last, pages) => {
      const loaded = pages.reduce((sum, page) => sum + page.items.length, 0);
      return loaded < last.total ? loaded : undefined;
    },
    retry: retryWhenUnreachable,
  });
}
