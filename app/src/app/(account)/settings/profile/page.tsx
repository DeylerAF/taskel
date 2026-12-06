'use client';

import { PasswordForm } from '@/components/settings/password-form';
import { ProfileForm } from '@/components/settings/profile-form';

/** `/settings/profile/`: name, language and time zone, then the password. */
export default function ProfilePage() {
  return (
    <div className="flex flex-col gap-6">
      <ProfileForm />
      <PasswordForm />
    </div>
  );
}
