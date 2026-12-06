import { useQuery } from '@tanstack/react-query';
import { getPortalSummary, listPortalProjects } from '@/lib/api/portal';
import { retryWhenUnreachable } from '@/lib/api/query';

// The projects a client may name in a new ticket (`['portal', 'projects']`). They change rarely, so they are not polled.

export function usePortalProjects() {
  return useQuery({
    queryKey: ['portal', 'projects'],
    queryFn: () => listPortalProjects({ limit: 200 }),
    retry: retryWhenUnreachable,
  });
}

// The counters of the portal home (`['portal', 'summary']`). A ticket change invalidates them with the ticket lists.

export function usePortalSummary() {
  return useQuery({
    queryKey: ['portal', 'summary'],
    queryFn: getPortalSummary,
    retry: retryWhenUnreachable,
  });
}
