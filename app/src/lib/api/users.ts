import type {
  CreateUser,
  CreatedUser,
  InviteLink,
  UpdateUser,
  UserDto,
  UserKind,
  UserList,
} from '@/types/api';
import { api } from './client';
import { queryString } from './query';

// The `/api/v1/users` endpoints of milestone M1 (docs/milestones/M1-identity.md, API). Staff see every account, a client
// admin the accounts of its own client, and a client user none (the server answers `forbidden`).

/** Filters of `GET /users`. Each one is optional, and they combine. */
export type UserFilters = {
  kind?: UserKind;
  client_id?: string;
  active?: boolean;
  q?: string;
  /** `false` for people only, `true` for agents only. */
  agent?: boolean;
  limit?: number;
  offset?: number;
};

export function listUsers(filters: UserFilters): Promise<UserList> {
  return api<UserList>(`/api/v1/users${queryString(filters)}`);
}

/** Creates an account and its invitation link. The link comes back in this answer only. */
export function createUser(body: CreateUser): Promise<CreatedUser> {
  return api<CreatedUser>('/api/v1/users', { method: 'POST', body });
}

export function updateUser(id: string, body: UpdateUser): Promise<UserDto> {
  return api<UserDto>(`/api/v1/users/${encodeURIComponent(id)}`, { method: 'PATCH', body });
}

/** A new invitation or reset link for an account. It cancels the links issued before it. */
export function inviteUser(id: string): Promise<InviteLink> {
  return api<InviteLink>(`/api/v1/users/${encodeURIComponent(id)}/invite`, { method: 'POST' });
}
