import type {
  AcceptInvite,
  ApiTokenList,
  ChangePassword,
  CreateToken,
  CreatedToken,
  InviteInfo,
  LoginRequest,
  LoginResponse,
  MeDto,
  SessionList,
  UpdateMe,
  UserDto,
} from '@/types/api';
import { api } from './client';

// The `/api/v1/auth` endpoints of milestone M1 (docs/milestones/M1-identity.md, API). Credential endpoints
// (tokens, sessions, password) need a session, not a personal token.

/** Signs in (public). The answer carries the session token, which the caller keeps. */
export function login(body: LoginRequest): Promise<LoginResponse> {
  return api<LoginResponse>('/api/v1/auth/login', { method: 'POST', body, anonymous: true });
}

/** Ends the current session on the server. */
export function logout(): Promise<void> {
  return api<void>('/api/v1/auth/logout', { method: 'POST' });
}

export function getMe(): Promise<MeDto> {
  return api<MeDto>('/api/v1/auth/me');
}

export function updateMe(body: UpdateMe): Promise<UserDto> {
  return api<UserDto>('/api/v1/auth/me', { method: 'PATCH', body });
}

export function changePassword(body: ChangePassword): Promise<void> {
  return api<void>('/api/v1/auth/password', { method: 'POST', body });
}

/** Open sessions of the caller, most recently used first. */
export function listSessions(): Promise<SessionList> {
  return api<SessionList>('/api/v1/auth/sessions?limit=200');
}

export function revokeSession(id: string): Promise<void> {
  return api<void>(`/api/v1/auth/sessions/${encodeURIComponent(id)}`, { method: 'DELETE' });
}

/** Live personal tokens of the caller (staff only). */
export function listTokens(): Promise<ApiTokenList> {
  return api<ApiTokenList>('/api/v1/auth/tokens?limit=200');
}

/** Creates a personal token. The answer holds the token itself, which is shown once. */
export function createToken(body: CreateToken): Promise<CreatedToken> {
  return api<CreatedToken>('/api/v1/auth/tokens', { method: 'POST', body });
}

export function revokeToken(id: string): Promise<void> {
  return api<void>(`/api/v1/auth/tokens/${encodeURIComponent(id)}`, { method: 'DELETE' });
}

/** Reads an invitation or reset link (public). Unusable links answer `not_found`. */
export function lookupInvite(token: string): Promise<InviteInfo> {
  return api<InviteInfo>('/api/v1/auth/invites/lookup', {
    method: 'POST',
    body: { token },
    anonymous: true,
  });
}

/** Sets the password from a link and signs the person in (public). */
export function acceptInvite(body: AcceptInvite): Promise<LoginResponse> {
  return api<LoginResponse>('/api/v1/auth/invites/accept', {
    method: 'POST',
    body,
    anonymous: true,
  });
}
