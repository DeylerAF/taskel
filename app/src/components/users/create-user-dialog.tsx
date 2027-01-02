'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo, useState } from 'react';
import { Controller, useForm, useWatch } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { FieldError } from '@/components/common/field-error';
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
  scopeInput,
  scopeIsEmpty,
} from '@/components/users/access-fields';
import { useProfiles } from '@/hooks/use-profiles';
import { useCreateUser } from '@/hooks/use-users';
import { ROLES_BY_KIND, USER_KINDS, USER_ROLES } from '@/lib/accounts';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import { KIND_LABEL_KEYS, ROLE_LABEL_KEYS } from '@/lib/labels';
import { boundedText, isOneOf } from '@/lib/validation';
import type { ClientDto, CreateUser, UserKind, UserRole } from '@/types/api';

/** The values of the form that creates an account of any kind. The kind is typed, so the resolver agrees with the form. */
interface CreateUserValues {
  email: string;
  name: string;
  kind: UserKind;
  role: UserRole;
  client_id: string;
}

const EMPTY_ACCOUNT: CreateUserValues = {
  email: '',
  name: '',
  kind: 'staff',
  role: 'member',
  client_id: '',
};

interface CreateUserDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The active clients a client account may belong to. */
  clients: ClientDto[];
  /** Called with the invitation link of the new account, which is shown once. */
  onCreated: (inviteUrl: string) => void;
}

/** Creates an account (`/users/`), of the kinds the signed-in person manages. The new account gets its invitation link. */
export function CreateUserDialog({
  open,
  onOpenChange,
  clients,
  onCreated,
}: CreateUserDialogProps) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{t('users.createTitle')}</DialogTitle>
          <DialogDescription>{t('users.createDescription')}</DialogDescription>
        </DialogHeader>
        <CreateUserForm clients={clients} onCreated={onCreated} />
      </DialogContent>
    </Dialog>
  );
}

function CreateUserForm({
  clients,
  onCreated,
}: {
  clients: ClientDto[];
  onCreated: (inviteUrl: string) => void;
}) {
  const t = useT();
  const can = useCan();
  const canTeam = can('team_manage');
  const kinds = USER_KINDS.filter((item) =>
    can(item === 'staff' ? 'team_manage' : 'client_accounts'),
  );
  const create = useCreateUser();

  const schema = useMemo(
    () =>
      z
        .object({
          email: z
            .string()
            .trim()
            .pipe(z.email(t('validation.emailInvalid'))),
          name: boundedText(1, 120, t('validation.nameLength')),
          kind: z.enum(USER_KINDS),
          role: z.enum(USER_ROLES),
          client_id: z.string(),
        })
        .refine((values) => values.kind === 'staff' || values.client_id !== '', {
          path: ['client_id'],
          message: t('validation.clientRequired'),
        }),
    [t],
  );

  const form = useForm<CreateUserValues>({
    resolver: zodResolver(schema),
    defaultValues: canTeam
      ? EMPTY_ACCOUNT
      : { ...EMPTY_ACCOUNT, kind: 'client', role: 'client_admin' },
  });
  // A new person of the team starts as a member with the whole scope, when the signed-in person may give that.
  const profiles = useProfiles(canTeam);
  const member = profiles.data?.items.find(
    (profile) => profile.builtin === 'member' && profile.permissions.every(can),
  );
  const [chosen, setChosen] = useState<AccessValue | null>(null);
  const access: AccessValue = chosen ?? {
    profileId: member?.id ?? '',
    all: true,
    clients: [],
    projects: [],
  };
  const [sent, setSent] = useState(false);
  const kind = useWatch({ control: form.control, name: 'kind' });
  const roles = ROLES_BY_KIND[kind];
  const emailError = form.formState.errors.email?.message;
  const nameError = form.formState.errors.name?.message;
  const clientError = form.formState.errors.client_id?.message;

  const onSubmit = form.handleSubmit((values) => {
    setSent(true);
    const staff = values.kind === 'staff';
    if (staff && (access.profileId === '' || scopeIsEmpty(access))) {
      return;
    }
    const isAdmin = profiles.data?.items.some(
      (profile) => profile.id === access.profileId && profile.builtin === 'admin',
    );
    const body: CreateUser = {
      email: values.email,
      name: values.name,
      kind: values.kind,
      role: staff ? (isAdmin ? 'admin' : 'member') : values.role,
      client_id: staff ? null : values.client_id,
      ...(staff ? { profile_id: access.profileId, scope: scopeInput(access) } : {}),
    };
    create.mutate(body, {
      onSuccess: (created) => {
        toast.success(t('users.created'));
        onCreated(created.invite_url);
      },
      onError: (error) =>
        toast.error(t(errorMessageKeyWith(error, { conflict: 'users.createConflict' }))),
    });
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="new-user-email">{t('common.email')}</Label>
        <Input
          id="new-user-email"
          type="email"
          autoComplete="off"
          aria-invalid={emailError ? true : undefined}
          aria-describedby={emailError ? 'new-user-email-error' : undefined}
          {...form.register('email')}
        />
        <FieldError id="new-user-email-error" message={emailError} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="new-user-name">{t('common.name')}</Label>
        <Input
          id="new-user-name"
          autoComplete="off"
          aria-invalid={nameError ? true : undefined}
          aria-describedby={nameError ? 'new-user-name-error' : undefined}
          {...form.register('name')}
        />
        <FieldError id="new-user-name-error" message={nameError} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="new-user-kind">{t('common.type')}</Label>
        <Controller
          control={form.control}
          name="kind"
          render={({ field }) => (
            <Select
              value={field.value}
              onValueChange={(next) => {
                if (isOneOf(USER_KINDS, next)) {
                  field.onChange(next);
                  // The role of the other kind would not fit, so the first role of the new kind is chosen.
                  form.setValue('role', ROLES_BY_KIND[next][0]);
                }
              }}
            >
              <SelectTrigger id="new-user-kind" className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {kinds.map((item) => (
                  <SelectItem key={item} value={item}>
                    {t(KIND_LABEL_KEYS[item])}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        />
      </div>
      {kind === 'client' ? (
        <div className="flex flex-col gap-2">
          <Label htmlFor="new-user-client">{t('common.client')}</Label>
          <Controller
            control={form.control}
            name="client_id"
            render={({ field }) => (
              <Select value={field.value} onValueChange={field.onChange}>
                <SelectTrigger id="new-user-client" className="w-full">
                  <SelectValue placeholder={t('users.chooseClient')} />
                </SelectTrigger>
                <SelectContent>
                  {clients.map((client) => (
                    <SelectItem key={client.id} value={client.id}>
                      {client.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          />
          {clients.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t('users.noActiveClients')}</p>
          ) : null}
          <FieldError id="new-user-client-error" message={clientError} />
        </div>
      ) : null}
      {kind === 'client' ? (
        <div className="flex flex-col gap-2">
          <Label htmlFor="new-user-role">{t('common.role')}</Label>
          <Controller
            control={form.control}
            name="role"
            render={({ field }) => (
              <Select
                value={field.value}
                onValueChange={(next) => {
                  if (isOneOf(USER_ROLES, next)) {
                    field.onChange(next);
                  }
                }}
              >
                <SelectTrigger id="new-user-role" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {roles.map((item) => (
                    <SelectItem key={item} value={item}>
                      {t(ROLE_LABEL_KEYS[item])}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          />
        </div>
      ) : (
        <AccessFields idPrefix="new-user" value={access} showErrors={sent} onChange={setChosen} />
      )}
      <DialogFooter>
        <Button type="submit" disabled={create.isPending}>
          {create.isPending ? t('common.saving') : t('users.createSubmit')}
        </Button>
      </DialogFooter>
    </form>
  );
}

interface CreateClientUserDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The client the new account belongs to. */
  client: { id: string; name: string };
  /** The roles the caller may give. One role is shown as text; several are a choice, the first one by default. */
  roles: readonly UserRole[];
  /** Called with the invitation link of the new account, which is shown once. */
  onCreated: (inviteUrl: string) => void;
}

/** Creates a client user of one client (the page of the client, and `/portal/users/`). */
export function CreateClientUserDialog({
  open,
  onOpenChange,
  client,
  roles,
  onCreated,
}: CreateClientUserDialogProps) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('users.createTitle')}</DialogTitle>
          <DialogDescription>
            {t('users.createClientDescription', { client: client.name })}
          </DialogDescription>
        </DialogHeader>
        <CreateClientUserForm client={client} roles={roles} onCreated={onCreated} />
      </DialogContent>
    </Dialog>
  );
}

function CreateClientUserForm({
  client,
  roles,
  onCreated,
}: {
  client: { id: string; name: string };
  roles: readonly UserRole[];
  onCreated: (inviteUrl: string) => void;
}) {
  const t = useT();
  const create = useCreateUser();

  const schema = useMemo(
    () =>
      z.object({
        email: z
          .string()
          .trim()
          .pipe(z.email(t('validation.emailInvalid'))),
        name: boundedText(1, 120, t('validation.nameLength')),
        role: z.enum(USER_ROLES),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: { email: '', name: '', role: roles[0] },
  });
  const emailError = form.formState.errors.email?.message;
  const nameError = form.formState.errors.name?.message;

  const onSubmit = form.handleSubmit((values) => {
    const body: CreateUser = {
      email: values.email,
      name: values.name,
      kind: 'client',
      role: values.role,
      client_id: client.id,
    };
    create.mutate(body, {
      onSuccess: (created) => {
        toast.success(t('users.created'));
        onCreated(created.invite_url);
      },
      onError: (error) =>
        toast.error(t(errorMessageKeyWith(error, { conflict: 'users.createConflict' }))),
    });
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="client-user-email">{t('common.email')}</Label>
        <Input
          id="client-user-email"
          type="email"
          autoComplete="off"
          aria-invalid={emailError ? true : undefined}
          aria-describedby={emailError ? 'client-user-email-error' : undefined}
          {...form.register('email')}
        />
        <FieldError id="client-user-email-error" message={emailError} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="client-user-name">{t('common.name')}</Label>
        <Input
          id="client-user-name"
          autoComplete="off"
          aria-invalid={nameError ? true : undefined}
          aria-describedby={nameError ? 'client-user-name-error' : undefined}
          {...form.register('name')}
        />
        <FieldError id="client-user-name-error" message={nameError} />
      </div>
      {roles.length > 1 ? (
        <div className="flex flex-col gap-2">
          <Label htmlFor="client-user-role">{t('common.role')}</Label>
          <Controller
            control={form.control}
            name="role"
            render={({ field }) => (
              <Select
                value={field.value}
                onValueChange={(next) => {
                  if (isOneOf(USER_ROLES, next)) {
                    field.onChange(next);
                  }
                }}
              >
                <SelectTrigger id="client-user-role" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {roles.map((item) => (
                    <SelectItem key={item} value={item}>
                      {t(ROLE_LABEL_KEYS[item])}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          />
        </div>
      ) : (
        <div className="flex flex-col gap-1">
          <span className="text-sm font-medium">{t('common.role')}</span>
          <span className="text-sm">{t(ROLE_LABEL_KEYS[roles[0]])}</span>
        </div>
      )}
      <DialogFooter>
        <Button type="submit" disabled={create.isPending}>
          {create.isPending ? t('common.saving') : t('users.createSubmit')}
        </Button>
      </DialogFooter>
    </form>
  );
}
