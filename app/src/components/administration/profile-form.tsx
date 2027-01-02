'use client';

import { useState } from 'react';
import { toast } from 'sonner';
import { CheckField } from '@/components/common/check-field';
import { FieldError } from '@/components/common/field-error';
import { Button } from '@/components/ui/button';
import { DialogFooter } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { useSaveProfile } from '@/hooks/use-profiles';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import { PERMISSION_HINT_KEYS, PERMISSION_LABEL_KEYS, PERMISSIONS } from '@/lib/permissions';
import { charCount } from '@/lib/validation';
import type { Permission } from '@/types/api';

/** A profile while it is written. `id` is null for a new one, a copy included. */
export interface ProfileDraft {
  id: string | null;
  name: string;
  permissions: readonly Permission[];
}

const NAME_LIMIT = 120;

/** Writes a profile: its name and what it allows. What the signed-in person may not do is shown and cannot be ticked. */
export function ProfileForm({ draft, onSaved }: { draft: ProfileDraft; onSaved: () => void }) {
  const t = useT();
  const can = useCan();
  const save = useSaveProfile();
  const [name, setName] = useState(draft.name);
  const [permissions, setPermissions] = useState<readonly Permission[]>(draft.permissions);
  const [nameError, setNameError] = useState(false);

  function submit() {
    const trimmed = name.trim();
    if (trimmed === '' || charCount(trimmed) > NAME_LIMIT) {
      setNameError(true);
      return;
    }
    save.mutate(
      { id: draft.id, body: { name: trimmed, permissions: [...permissions] } },
      {
        onSuccess: () => {
          toast.success(t('profiles.saved'));
          onSaved();
        },
        onError: (error) =>
          toast.error(t(errorMessageKeyWith(error, { conflict: 'profiles.conflict' }))),
      },
    );
  }

  return (
    <form
      noValidate
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <div className="flex flex-col gap-2">
        <Label htmlFor="profile-name">{t('common.name')}</Label>
        <Input
          id="profile-name"
          autoComplete="off"
          value={name}
          aria-invalid={nameError ? true : undefined}
          aria-describedby={nameError ? 'profile-name-error' : undefined}
          onChange={(event) => {
            setName(event.target.value);
            setNameError(false);
          }}
        />
        <FieldError
          id="profile-name-error"
          message={nameError ? t('validation.nameLength') : undefined}
        />
      </div>
      <fieldset className="flex flex-col gap-3">
        <legend className="mb-3 text-sm font-medium">{t('profiles.permissions')}</legend>
        {PERMISSIONS.map((permission) => (
          <CheckField
            key={permission}
            id={`profile-${permission}`}
            label={t(PERMISSION_LABEL_KEYS[permission])}
            hint={t(PERMISSION_HINT_KEYS[permission])}
            checked={permissions.includes(permission)}
            disabled={!can(permission)}
            onCheckedChange={(checked) =>
              setPermissions((now) =>
                checked ? [...now, permission] : now.filter((other) => other !== permission),
              )
            }
          />
        ))}
      </fieldset>
      <DialogFooter>
        <Button type="submit" disabled={save.isPending}>
          {save.isPending ? t('common.saving') : t('common.save')}
        </Button>
      </DialogFooter>
    </form>
  );
}
