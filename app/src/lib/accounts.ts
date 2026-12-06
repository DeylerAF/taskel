import type { UserKind, UserRole } from '@/types/api';

// Kinds, roles and filters of accounts and clients, shared by the users and clients screens. The server decides what
// each role may do (docs/milestones/M1-identity.md, Permissions); these lists only shape the forms.

/** The kinds of account, in the order the forms offer them. */
export const USER_KINDS = ['staff', 'client'] as const;

/** Every role. `ROLES_BY_KIND` says which of them fit each kind. */
export const USER_ROLES = ['admin', 'member', 'client_admin', 'client_user'] as const;

export const ROLES_BY_KIND: Record<UserKind, readonly UserRole[]> = {
  staff: ['admin', 'member'],
  client: ['client_admin', 'client_user'],
};

/** The status filter of a list: every entry, only the active ones, or only the inactive ones. */
export const STATUS_FILTERS = ['all', 'active', 'inactive'] as const;

export type StatusFilter = (typeof STATUS_FILTERS)[number];

/** The `active` query value of a status filter. `undefined` leaves the filter out. */
export function activeParam(status: StatusFilter): boolean | undefined {
  if (status === 'all') {
    return undefined;
  }
  return status === 'active';
}

/** A client identifier as the server accepts it (docs/milestones/M1-identity.md, client slugs): 2 to 49 characters. */
export const SLUG_PATTERN = /^[a-z0-9][a-z0-9-]{1,48}$/;
