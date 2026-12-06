'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useMemo } from 'react';
import { useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { FieldError } from '@/components/common/field-error';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { changePassword } from '@/lib/api/auth';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import { newPasswordSchema } from '@/lib/validation';

interface PasswordValues {
  current_password: string;
  new_password: string;
  confirm_password: string;
}

/**
 * Changes the password. The other sessions of the account end; the session that made the change and the personal
 * tokens stay.
 */
export function PasswordForm() {
  const t = useT();
  const user = useCurrentUser();
  const queryClient = useQueryClient();

  const schema = useMemo(
    () =>
      z
        .object({
          current_password: z.string().min(1, t('validation.passwordRequired')),
          new_password: newPasswordSchema(
            user.email,
            t('validation.passwordLength'),
            t('validation.passwordEmail'),
          ),
          confirm_password: z.string(),
        })
        .refine((values) => values.new_password === values.confirm_password, {
          message: t('validation.passwordMismatch'),
          path: ['confirm_password'],
        }),
    [t, user.email],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: { current_password: '', new_password: '', confirm_password: '' },
  });

  const change = useMutation({
    mutationFn: (values: PasswordValues) =>
      changePassword({
        current_password: values.current_password,
        new_password: values.new_password,
      }),
    onSuccess: () => {
      form.reset();
      void queryClient.invalidateQueries({ queryKey: ['sessions'] });
      toast.success(t('password.changed'));
    },
    onError: (error) => {
      if (
        error instanceof ApiError &&
        error.code === 'validation' &&
        'current_password' in error.fields
      ) {
        form.setError('current_password', { message: t('password.currentWrong') });
        return;
      }
      toast.error(t(errorMessageKey(error)));
    },
  });

  const currentError = form.formState.errors.current_password?.message;
  const newError = form.formState.errors.new_password?.message;
  const confirmError = form.formState.errors.confirm_password?.message;

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('password.title')}</CardTitle>
        <CardDescription>{t('password.description')}</CardDescription>
      </CardHeader>
      <CardContent>
        <form
          noValidate
          className="flex max-w-md flex-col gap-4"
          onSubmit={form.handleSubmit((values) => change.mutate(values))}
        >
          <div className="flex flex-col gap-2">
            <Label htmlFor="password-current">{t('password.current')}</Label>
            <Input
              id="password-current"
              type="password"
              autoComplete="current-password"
              aria-invalid={currentError ? true : undefined}
              aria-describedby={currentError ? 'password-current-error' : undefined}
              {...form.register('current_password')}
            />
            <FieldError id="password-current-error" message={currentError} />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="password-new">{t('password.new')}</Label>
            <Input
              id="password-new"
              type="password"
              autoComplete="new-password"
              aria-invalid={newError ? true : undefined}
              aria-describedby={newError ? 'password-new-error' : undefined}
              {...form.register('new_password')}
            />
            <FieldError id="password-new-error" message={newError} />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="password-confirm">{t('password.confirm')}</Label>
            <Input
              id="password-confirm"
              type="password"
              autoComplete="new-password"
              aria-invalid={confirmError ? true : undefined}
              aria-describedby={confirmError ? 'password-confirm-error' : undefined}
              {...form.register('confirm_password')}
            />
            <FieldError id="password-confirm-error" message={confirmError} />
          </div>
          <div>
            <Button type="submit" disabled={change.isPending}>
              {change.isPending ? t('common.saving') : t('password.submit')}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}
