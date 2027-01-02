'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo, useState } from 'react';
import { Controller, useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { DetailItem } from '@/components/common/detail-item';
import { FieldError } from '@/components/common/field-error';
import { SwitchField } from '@/components/common/switch-field';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import {
  AccessFields,
  type AccessValue,
  accessValue,
  sameScope,
  scopeInput,
  scopeIsEmpty,
} from '@/components/users/access-fields';
import { useUpdateUser } from '@/hooks/use-users';
import { ROLES_BY_KIND, USER_ROLES } from '@/lib/accounts';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { useAuth } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import { ROLE_LABEL_KEYS } from '@/lib/labels';
import { boundedText, isOneOf } from '@/lib/validation';
import type { UpdateUser, UserDto } from '@/types/api';

interface EditUserDialogProps {
  /** The account to edit, or null while the dialog is closed. */
  user: UserDto | null;
  /** The signed-in person. Their own account keeps its access and stays active. */
  viewerId: string;
  /** Staff change the access of an account too: a profile and a scope, or the role of a client user. A client admin does not. */
  canChangeRole: boolean;
  onClose: () => void;
}

/**
 * Edits an account: its name, its access (docs/permissions.md) and whether it is active (docs/milestones/M1-identity.md, Rules). Only the
 * fields that changed are sent, and the server records each change.
 */
export function EditUserDialog({ user, viewerId, canChangeRole, onClose }: EditUserDialogProps) {
  return (
    <Dialog
      open={user !== null}
      onOpenChange={(open) => {
        if (!open) {
          onClose();
        }
      }}
    >
      <DialogContent className="max-h-[90vh] overflow-y-auto">
        {user ? (
          <EditUserForm
            key={user.id}
            user={user}
            isSelf={user.id === viewerId}
            canChangeRole={canChangeRole}
            onDone={onClose}
          />
        ) : null}
      </DialogContent>
    </Dialog>
  );
}

function EditUserForm({
  user,
  isSelf,
  canChangeRole,
  onDone,
}: {
  user: UserDto;
  isSelf: boolean;
  canChangeRole: boolean;
  onDone: () => void;
}) {
  const t = useT();
  const { replaceUser } = useAuth();
  const update = useUpdateUser();

  const schema = useMemo(
    () =>
      z.object({
        name: boundedText(1, 120, t('validation.nameLength')),
        role: z.enum(USER_ROLES),
        is_active: z.boolean(),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: { name: user.name, role: user.role, is_active: user.is_active },
  });
  const before = user.access ? accessValue(user.access) : null;
  const [access, setAccess] = useState<AccessValue | null>(before);
  const [sent, setSent] = useState(false);
  const nameError = form.formState.errors.name?.message;
  const roleOptions = ROLES_BY_KIND[user.kind];

  const onSubmit = form.handleSubmit((values) => {
    setSent(true);
    const body: UpdateUser = {};
    if (canChangeRole && access && before) {
      if (scopeIsEmpty(access)) {
        return;
      }
      if (access.profileId !== before.profileId) {
        body.profile_id = access.profileId;
      }
      if (!sameScope(access, before)) {
        body.scope = scopeInput(access);
      }
    }
    if (values.name !== user.name) {
      body.name = values.name;
    }
    if (canChangeRole && values.role !== user.role) {
      body.role = values.role;
    }
    if (values.is_active !== user.is_active) {
      body.is_active = values.is_active;
    }
    if (Object.keys(body).length === 0) {
      onDone();
      return;
    }
    update.mutate(
      { id: user.id, body },
      {
        onSuccess: (updated) => {
          toast.success(t('users.saved'));
          if (isSelf) {
            // The account in the top bar and in every page follows the change.
            replaceUser(updated);
          }
          onDone();
        },
        onError: (error) =>
          toast.error(t(errorMessageKeyWith(error, { conflict: 'users.updateConflict' }))),
      },
    );
  });

  return (
    <>
      <DialogHeader>
        <DialogTitle>{t('users.editTitle')}</DialogTitle>
        <DialogDescription>
          {canChangeRole ? t('users.editDescription') : t('users.editDescriptionClient')}
        </DialogDescription>
      </DialogHeader>
      <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
        <dl className="grid gap-4 sm:grid-cols-2">
          <DetailItem label={t('common.email')} value={user.email} />
          {canChangeRole && (access !== null || user.kind === 'client') ? null : (
            <DetailItem label={t('common.role')} value={t(ROLE_LABEL_KEYS[user.role])} />
          )}
        </dl>
        <div className="flex flex-col gap-2">
          <Label htmlFor="edit-user-name">{t('common.name')}</Label>
          <Input
            id="edit-user-name"
            autoComplete="off"
            aria-invalid={nameError ? true : undefined}
            aria-describedby={nameError ? 'edit-user-name-error' : undefined}
            {...form.register('name')}
          />
          <FieldError id="edit-user-name-error" message={nameError} />
        </div>
        {canChangeRole && user.kind === 'client' ? (
          <div className="flex flex-col gap-2">
            <Label htmlFor="edit-user-role">{t('common.role')}</Label>
            <Controller
              control={form.control}
              name="role"
              render={({ field }) => (
                <Select
                  value={field.value}
                  disabled={isSelf}
                  onValueChange={(next) => {
                    if (isOneOf(USER_ROLES, next)) {
                      field.onChange(next);
                    }
                  }}
                >
                  <SelectTrigger id="edit-user-role" className="w-full sm:w-64">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {roleOptions.map((item) => (
                      <SelectItem key={item} value={item}>
                        {t(ROLE_LABEL_KEYS[item])}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            />
          </div>
        ) : null}
        {canChangeRole && access ? (
          <>
            <AccessFields
              idPrefix="edit-user"
              value={access}
              current={user.access}
              disabled={isSelf}
              showErrors={sent}
              onChange={setAccess}
            />
            {isSelf ? (
              <p className="text-sm text-muted-foreground">{t('access.selfHint')}</p>
            ) : null}
          </>
        ) : null}
        <Controller
          control={form.control}
          name="is_active"
          render={({ field }) => (
            <SwitchField
              id="edit-user-active"
              label={t('users.active')}
              hint={isSelf ? t('users.selfHint') : t('users.activeHint')}
              checked={field.value}
              disabled={isSelf}
              onCheckedChange={field.onChange}
            />
          )}
        />
        <DialogFooter>
          <Button type="submit" disabled={update.isPending}>
            {update.isPending ? t('common.saving') : t('common.save')}
          </Button>
        </DialogFooter>
      </form>
    </>
  );
}
