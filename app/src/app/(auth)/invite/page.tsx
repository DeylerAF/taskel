'use client';

import { InviteForm } from '@/components/auth/invite-form';

/** `/invite/#token=…`: sets the password of an invitation or a reset, then signs the person in. */
export default function InvitePage() {
  return <InviteForm />;
}
