import type { UserKind } from '@/types/api';

/** Where a person lands after signing in, and where the guards send them when they open the other kind's pages. */
export function homePathFor(kind: UserKind): '/dashboard/' | '/portal/' {
  return kind === 'staff' ? '/dashboard/' : '/portal/';
}
