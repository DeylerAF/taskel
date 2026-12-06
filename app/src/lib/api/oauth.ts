import type { OAuthDecision, OAuthGrantList, OAuthRequestDto } from '@/types/api';
import { api, ApiError } from './client';

// The consent and connected-application endpoints of milestone M5 (docs/milestones/M5-oauth.md, Endpoints and App). They need a
// staff session; a client user or a personal token gets `forbidden`.

/** The pending request of the consent page: who asks, where the answer goes and what is granted. */
export function getConsentRequest(requestId: string): Promise<OAuthRequestDto> {
  return api<OAuthRequestDto>(`/api/v1/oauth/requests/${encodeURIComponent(requestId)}`);
}

/** Approves the request. The answer names the address the browser goes to, with the code. */
export function approveConsentRequest(requestId: string): Promise<OAuthDecision> {
  return api<OAuthDecision>(`/api/v1/oauth/requests/${encodeURIComponent(requestId)}/approve`, {
    method: 'POST',
  });
}

/** Denies the request. The answer names the address the browser goes to, with `access_denied`. */
export function denyConsentRequest(requestId: string): Promise<OAuthDecision> {
  return api<OAuthDecision>(`/api/v1/oauth/requests/${encodeURIComponent(requestId)}/deny`, {
    method: 'POST',
  });
}

/** The live connected applications of the caller, newest first. */
export function listConnectedApplications(): Promise<OAuthGrantList> {
  return api<OAuthGrantList>('/api/v1/oauth/grants?limit=200');
}

/** Disconnects one of the caller's applications: its grant and every token of it end at once. */
export function disconnectApplication(id: string): Promise<void> {
  return api<void>(`/api/v1/oauth/grants/${encodeURIComponent(id)}`, { method: 'DELETE' });
}

/**
 * The address of the MCP endpoint as Claude must receive it: the `resource` of the protected-resource metadata (RFC 9728,
 * milestone M5-A). The document is public, so it is read without a session and without a bearer token.
 */
export async function getMcpAddress(): Promise<string> {
  const document = await api<{ resource?: unknown }>('/.well-known/oauth-protected-resource/mcp', {
    anonymous: true,
  });
  if (typeof document?.resource !== 'string' || document.resource === '') {
    throw new ApiError(200, 'invalid_response', 'The metadata names no resource.');
  }
  return document.resource;
}
