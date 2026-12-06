'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Copy } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { ConfirmAction } from '@/components/common/confirm-action';
import { FieldError } from '@/components/common/field-error';
import { ConnectClaudeCard } from '@/components/settings/connect-claude';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Skeleton } from '@/components/ui/skeleton';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { createToken, listTokens, revokeToken } from '@/lib/api/auth';
import { errorMessageKey } from '@/lib/api/errors';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { boundedText } from '@/lib/validation';
import type { CreatedToken } from '@/types/api';

const DEFAULT_EXPIRY_DAYS = 90;

interface TokenValues {
  name: string;
  expires_in_days: number;
}

/**
 * Personal tokens of a staff member (docs/milestones/M1-identity.md, App). A new token is shown once, with a copy
 * button; it cannot be read again, only revoked.
 */
export function TokensPanel() {
  const t = useT();
  const { locale } = useI18n();
  const user = useCurrentUser();
  const queryClient = useQueryClient();
  // Read once per visit: a token that expires during the visit is shown as expired on the next one.
  const [now] = useState(() => Date.now());
  const [created, setCreated] = useState<CreatedToken | null>(null);

  const tokens = useQuery({ queryKey: ['tokens'], queryFn: listTokens });

  const schema = useMemo(
    () =>
      z.object({
        name: boundedText(1, 80, t('validation.tokenNameLength')),
        expires_in_days: z
          .number({ error: t('validation.days') })
          .int(t('validation.days'))
          .min(1, t('validation.days'))
          .max(365, t('validation.days')),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: { name: '', expires_in_days: DEFAULT_EXPIRY_DAYS },
  });

  const create = useMutation({
    mutationFn: (values: TokenValues) => createToken(values),
    onSuccess: (response) => {
      setCreated(response);
      form.reset({ name: '', expires_in_days: DEFAULT_EXPIRY_DAYS });
      void queryClient.invalidateQueries({ queryKey: ['tokens'] });
    },
    onError: (error) => toast.error(t(errorMessageKey(error))),
  });

  const revoke = useMutation({
    mutationFn: (id: string) => revokeToken(id),
    onSuccess: () => {
      toast.success(t('tokens.revoked'));
      void queryClient.invalidateQueries({ queryKey: ['tokens'] });
    },
    onError: (error) => toast.error(t(errorMessageKey(error))),
  });

  async function copyCreated(token: string) {
    try {
      await navigator.clipboard.writeText(token);
      toast.success(t('common.copied'));
    } catch {
      toast.error(t('common.copyFailed'));
    }
  }

  const nameError = form.formState.errors.name?.message;
  const daysError = form.formState.errors.expires_in_days?.message;
  const items = tokens.data?.items ?? [];

  return (
    <div className="flex flex-col gap-6">
      <Card>
        <CardHeader>
          <CardTitle>{t('tokens.title')}</CardTitle>
          <CardDescription>{t('tokens.description')}</CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-6">
          {created ? (
            <div
              role="status"
              className="flex flex-col gap-3 rounded-lg border border-border bg-muted/40 p-4"
            >
              <p className="font-medium">{t('tokens.createdTitle')}</p>
              <p className="text-sm text-muted-foreground">{t('tokens.createdDescription')}</p>
              <div className="flex flex-col gap-2 sm:flex-row">
                <Input
                  readOnly
                  value={created.token}
                  aria-label={t('tokens.createdTitle')}
                  className="font-mono text-xs"
                  onFocus={(event) => event.currentTarget.select()}
                />
                <Button
                  type="button"
                  variant="outline"
                  onClick={() => {
                    void copyCreated(created.token);
                  }}
                >
                  <Copy aria-hidden="true" />
                  {t('tokens.copyToken')}
                </Button>
              </div>
              <div>
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  onClick={() => setCreated(null)}
                >
                  {t('tokens.dismiss')}
                </Button>
              </div>
            </div>
          ) : null}

          <form
            noValidate
            className="grid gap-4 sm:grid-cols-[1fr_10rem_auto] sm:items-end"
            onSubmit={form.handleSubmit((values) => create.mutate(values))}
          >
            <div className="flex flex-col gap-2">
              <Label htmlFor="token-name">{t('tokens.name')}</Label>
              <Input
                id="token-name"
                placeholder={t('tokens.namePlaceholder')}
                aria-invalid={nameError ? true : undefined}
                aria-describedby={nameError ? 'token-name-error' : undefined}
                {...form.register('name')}
              />
              <FieldError id="token-name-error" message={nameError} />
            </div>
            <div className="flex flex-col gap-2">
              <Label htmlFor="token-days">{t('tokens.days')}</Label>
              <Input
                id="token-days"
                type="number"
                inputMode="numeric"
                min={1}
                max={365}
                step={1}
                aria-invalid={daysError ? true : undefined}
                aria-describedby={daysError ? 'token-days-error' : undefined}
                {...form.register('expires_in_days', { valueAsNumber: true })}
              />
              <FieldError id="token-days-error" message={daysError} />
            </div>
            <Button type="submit" disabled={create.isPending}>
              {create.isPending ? t('tokens.creating') : t('tokens.create')}
            </Button>
          </form>

          {tokens.isPending ? <Skeleton className="h-24 w-full" /> : null}
          {tokens.isError ? (
            <p role="alert" className="text-sm text-destructive">
              {t(errorMessageKey(tokens.error))}
            </p>
          ) : null}
          {tokens.isSuccess && items.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t('tokens.empty')}</p>
          ) : null}
          {tokens.isSuccess && items.length > 0 ? (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>{t('tokens.name')}</TableHead>
                  <TableHead>{t('tokens.hint')}</TableHead>
                  <TableHead>{t('tokens.created')}</TableHead>
                  <TableHead>{t('tokens.lastUsed')}</TableHead>
                  <TableHead>{t('tokens.expires')}</TableHead>
                  <TableHead>
                    <span className="sr-only">{t('common.actions')}</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {items.map((token) => {
                  const expired = token.expires_at !== null && Date.parse(token.expires_at) <= now;
                  return (
                    <TableRow key={token.id}>
                      <TableCell className="font-medium">{token.name}</TableCell>
                      <TableCell className="font-mono text-xs">…{token.token_hint}</TableCell>
                      {/* The dates may wrap: with them on one line the revoke action falls outside the card. */}
                      <TableCell>
                        {formatDateTime(token.created_at, locale, user.timezone)}
                      </TableCell>
                      <TableCell>
                        {token.last_used_at
                          ? formatDateTime(token.last_used_at, locale, user.timezone)
                          : t('common.never')}
                      </TableCell>
                      <TableCell>
                        <span className="flex flex-wrap items-center gap-2">
                          {formatDateTime(token.expires_at, locale, user.timezone) || '-'}
                          {expired ? (
                            <Badge variant="destructive">{t('common.expired')}</Badge>
                          ) : null}
                        </span>
                      </TableCell>
                      <TableCell className="text-right">
                        <ConfirmAction
                          trigger={
                            <Button variant="outline" size="sm" disabled={revoke.isPending}>
                              {t('common.revoke')}
                            </Button>
                          }
                          title={t('tokens.revokeTitle')}
                          description={t('tokens.revokeDescription')}
                          confirmLabel={t('common.revoke')}
                          onConfirm={() => revoke.mutate(token.id)}
                        />
                      </TableCell>
                    </TableRow>
                  );
                })}
              </TableBody>
            </Table>
          ) : null}
        </CardContent>
      </Card>
      <ConnectClaudeCard token={created?.token ?? null} />
    </div>
  );
}
