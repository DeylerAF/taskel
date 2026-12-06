'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMutation, useQuery } from '@tanstack/react-query';
import Link from 'next/link';
import { useRouter } from 'next/navigation';
import { useEffect, useMemo, useState } from 'react';
import { useForm } from 'react-hook-form';
import { z } from '@/lib/zod';
import { LoadingState, ServerUnreachable } from '@/components/auth/session-states';
import { DetailItem } from '@/components/common/detail-item';
import { FieldError } from '@/components/common/field-error';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { useMounted } from '@/hooks/use-mounted';
import { acceptInvite, lookupInvite } from '@/lib/api/auth';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { useAuth } from '@/lib/auth/auth-provider';
import { homePathFor } from '@/lib/auth/home';
import { type Translate, useT } from '@/lib/i18n/i18n-provider';
import { isDesktop } from '@/lib/platform';
import { newPasswordSchema } from '@/lib/validation';
import type { InviteInfo } from '@/types/api';

/**
 * The token of `/invite/#token=…`. It rides in the fragment, which browsers never send to a server. It is read
 * once, on the client, and the fragment is then removed from the address bar.
 */
function readInviteToken(): string | null {
  if (typeof window === 'undefined') {
    return null;
  }
  const token = new URLSearchParams(window.location.hash.replace(/^#/, '')).get('token');
  return token && token.length > 0 ? token : null;
}

/** The text under the form when a link cannot be used any more. The server does not say which reason applies. */
function acceptErrorText(error: unknown, t: Translate): string {
  if (error instanceof ApiError && error.code === 'not_found') {
    return t('invite.invalid');
  }
  return t(errorMessageKey(error));
}

/** Sets the password of an invitation or a reset, then signs the person in. */
export function InviteForm() {
  const mounted = useMounted();
  const [token] = useState<string | null>(() => readInviteToken());
  const invite = useQuery({
    queryKey: ['invite', token],
    queryFn: () => lookupInvite(token ?? ''),
    enabled: mounted && token !== null,
    retry: false,
  });

  useEffect(() => {
    if (token !== null && window.location.hash !== '') {
      window.history.replaceState(
        window.history.state,
        '',
        `${window.location.pathname}${window.location.search}`,
      );
    }
  }, [token]);

  if (!mounted) {
    return <LoadingState />;
  }
  if (token === null) {
    return <InviteUnusable />;
  }
  if (invite.isPending) {
    return <LoadingState />;
  }
  if (invite.isError) {
    if (invite.error instanceof ApiError && invite.error.code === 'not_found') {
      return <InviteUnusable />;
    }
    return <ServerUnreachable onRetry={() => void invite.refetch()} />;
  }
  return <InviteAcceptForm token={token} info={invite.data} />;
}

/** The link cannot be used: expired, already used, superseded, or the account cannot sign in. */
function InviteUnusable() {
  const t = useT();

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('invite.unusableTitle')}</CardTitle>
        <CardDescription>{t('invite.invalid')}</CardDescription>
      </CardHeader>
      <CardContent>
        <Button asChild variant="outline">
          <Link href="/login/">{t('invite.goToLogin')}</Link>
        </Button>
      </CardContent>
    </Card>
  );
}

function InviteAcceptForm({ token, info }: { token: string; info: InviteInfo }) {
  const t = useT();
  const router = useRouter();
  const { signIn } = useAuth();

  const schema = useMemo(
    () =>
      z
        .object({
          password: newPasswordSchema(
            info.email,
            t('validation.passwordLength'),
            t('validation.passwordEmail'),
          ),
          confirm: z.string(),
        })
        .refine((values) => values.password === values.confirm, {
          message: t('validation.passwordMismatch'),
          path: ['confirm'],
        }),
    [t, info.email],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: { password: '', confirm: '' },
  });

  const accept = useMutation({
    mutationFn: (values: { password: string }) =>
      acceptInvite({
        token,
        password: values.password,
        client: isDesktop() ? 'desktop' : 'web',
      }),
    onSuccess: (response) => {
      signIn(response);
      router.replace(homePathFor(response.user.kind));
    },
  });

  const isReset = info.purpose === 'reset';
  const passwordError = form.formState.errors.password?.message;
  const confirmError = form.formState.errors.confirm?.message;

  return (
    <Card>
      <CardHeader>
        <CardTitle>{isReset ? t('invite.titleReset') : t('invite.title')}</CardTitle>
        <CardDescription>
          {isReset ? t('invite.resetDescription') : t('invite.description')}
        </CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-6">
        <dl className="grid gap-4 text-sm">
          <DetailItem label={t('invite.name')} value={info.name} />
          <DetailItem label={t('invite.email')} value={info.email} />
          {info.client_name ? (
            <DetailItem label={t('invite.client')} value={info.client_name} />
          ) : null}
        </dl>
        <form
          noValidate
          className="flex flex-col gap-4"
          onSubmit={form.handleSubmit((values) => accept.mutate({ password: values.password }))}
        >
          <div className="flex flex-col gap-2">
            <Label htmlFor="invite-password">{t('invite.password')}</Label>
            <Input
              id="invite-password"
              type="password"
              autoComplete="new-password"
              aria-invalid={passwordError ? true : undefined}
              aria-describedby={passwordError ? 'invite-password-error' : undefined}
              {...form.register('password')}
            />
            <FieldError id="invite-password-error" message={passwordError} />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="invite-confirm">{t('invite.confirm')}</Label>
            <Input
              id="invite-confirm"
              type="password"
              autoComplete="new-password"
              aria-invalid={confirmError ? true : undefined}
              aria-describedby={confirmError ? 'invite-confirm-error' : undefined}
              {...form.register('confirm')}
            />
            <FieldError id="invite-confirm-error" message={confirmError} />
          </div>
          {accept.isError ? (
            <p role="alert" className="text-sm text-destructive">
              {acceptErrorText(accept.error, t)}
            </p>
          ) : null}
          <Button type="submit" className="w-full" disabled={accept.isPending}>
            {accept.isPending ? t('invite.submitting') : t('invite.submit')}
          </Button>
        </form>
      </CardContent>
    </Card>
  );
}
