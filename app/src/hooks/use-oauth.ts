'use client';

import { useQuery } from '@tanstack/react-query';
import { getConsentRequest, getMcpAddress, listConnectedApplications } from '@/lib/api/oauth';
import { retryWhenUnreachable } from '@/lib/api/query';

// Queries of the consent page and of the Claude settings (milestone M5-C). The answers of a decision are not cached here: the
// consent page makes its one decision and then leaves.

/** The pending request of a consent page. Keyed by the request id, so no other request's answer is ever shown. */
export function useConsentRequest(requestId: string) {
  return useQuery({
    queryKey: ['oauth', 'request', requestId],
    queryFn: () => getConsentRequest(requestId),
    retry: retryWhenUnreachable,
  });
}

/** The connected applications of the caller. */
export function useConnectedApplications() {
  return useQuery({
    queryKey: ['oauth', 'grants'],
    queryFn: listConnectedApplications,
    retry: retryWhenUnreachable,
  });
}

/** The MCP address of the server the app talks to. Its key holds the server address, so a new address asks again. */
export function useMcpAddress(serverUrl: string) {
  return useQuery({
    queryKey: ['oauth', 'mcp-address', serverUrl],
    queryFn: getMcpAddress,
    retry: retryWhenUnreachable,
  });
}
