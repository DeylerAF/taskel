'use client';

import { UsersPanel } from '@/components/users/users-panel';

/** `/users/`: the accounts of staff and of the clients. Members read the list; administrators change it. */
export default function UsersPage() {
  return <UsersPanel />;
}
