'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMutation } from '@tanstack/react-query';
import { useRouter } from 'next/navigation';
import { useEffect, useMemo } from 'react';
import { useForm } from 'react-hook-form';
import { z } from '@/lib/zod';
import { LoadingState } from '@/components/auth/session-states';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { login } from '@/lib/api/auth';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { useAuth } from '@/lib/auth/auth-provider';
import { homePathFor } from '@/lib/auth/home';
import { appPathOf } from '@/lib/auth/return-path';
import { type Translate, useT } from '@/lib/i18n/i18n-provider';
import { isDesktop } from '@/lib/platform';
import type { UserKind } from '@/types/api';

interface LoginValues {
  email: string;
  password: string;
}

/**
 * The page the person goes to after signing in: the `next` address they came from (milestone M5-C), when it is a path of this
 * app, and otherwise the home page of their kind.
 */
function destinationAfterSignIn(next: string | null | undefined, kind: UserKind): string {
  return appPathOf(next) ?? homePathFor(kind);
}

/** The text under the form for a failed sign-in. A wrong password and an unknown address share one answer. */
function loginErrorText(error: unknown, t: Translate): string {
  if (error instanceof ApiError && error.code === 'rate_limited') {
    return error.retryAfter
      ? t('login.rateLimitedWait', { minutes: Math.max(1, Math.ceil(error.retryAfter / 60)) })
      : t('login.rateLimited');
  }
  if (error instanceof ApiError && error.code === 'unauthorized') {
    return t('login.invalid');
  }
  return t(errorMessageKey(error));
}

/**
 * The sign-in form (docs/milestones/M1-identity.md, App). A session that already exists goes straight to the
 * person's home, or to the `next` address they came from (milestone M5-C). The form waits while the session is being
 * checked, so it never flashes for a signed-in person.
 */
export function LoginForm({ next = null }: { next?: string | null }) {
  const t = useT();
  const router = useRouter();
  const { status, user, signIn } = useAuth();
  const kind = user?.kind;

  useEffect(() => {
    if (status === 'authenticated' && kind) {
      router.replace(destinationAfterSignIn(next, kind));
    }
  }, [status, kind, next, router]);

  const schema = useMemo(
    () =>
      z.object({
        email: z.email(t('validation.emailInvalid')),
        password: z.string().min(1, t('validation.passwordRequired')),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: { email: '', password: '' },
  });

  const signInMutation = useMutation({
    mutationFn: (values: LoginValues) =>
      login({
        email: values.email.trim(),
        password: values.password,
        client: isDesktop() ? 'desktop' : 'web',
      }),
    onSuccess: (response) => {
      signIn(response);
      router.replace(destinationAfterSignIn(next, response.user.kind));
    },
  });

  if (status !== 'anonymous' && status !== 'unreachable') {
    return <LoadingState />;
  }

  const emailError = form.formState.errors.email?.message;
  const passwordError = form.formState.errors.password?.message;

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('login.title')}</CardTitle>
        <CardDescription>{t('login.description')}</CardDescription>
      </CardHeader>
      <CardContent>
        <form
          noValidate
          className="flex flex-col gap-4"
          onSubmit={form.handleSubmit((values) => signInMutation.mutate(values))}
        >
          <div className="flex flex-col gap-2">
            <Label htmlFor="login-email">{t('login.email')}</Label>
            <Input
              id="login-email"
              type="email"
              autoComplete="username"
              aria-invalid={emailError ? true : undefined}
              aria-describedby={emailError ? 'login-email-error' : undefined}
              {...form.register('email')}
            />
            {emailError ? (
              <p id="login-email-error" className="text-sm text-destructive">
                {emailError}
              </p>
            ) : null}
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="login-password">{t('login.password')}</Label>
            <Input
              id="login-password"
              type="password"
              autoComplete="current-password"
              aria-invalid={passwordError ? true : undefined}
              aria-describedby={passwordError ? 'login-password-error' : undefined}
              {...form.register('password')}
            />
            {passwordError ? (
              <p id="login-password-error" className="text-sm text-destructive">
                {passwordError}
              </p>
            ) : null}
          </div>
          {signInMutation.isError ? (
            <p role="alert" className="text-sm text-destructive">
              {loginErrorText(signInMutation.error, t)}
            </p>
          ) : null}
          <Button type="submit" className="w-full" disabled={signInMutation.isPending}>
            {signInMutation.isPending ? t('login.submitting') : t('login.submit')}
          </Button>
        </form>
      </CardContent>
    </Card>
  );
}
