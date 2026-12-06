'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMutation } from '@tanstack/react-query';
import { useMemo } from 'react';
import { Controller, useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { DetailItem } from '@/components/common/detail-item';
import { FieldError } from '@/components/common/field-error';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { updateMe } from '@/lib/api/auth';
import { errorMessageKey } from '@/lib/api/errors';
import { useAuth, useCurrentUser } from '@/lib/auth/auth-provider';
import { timeZoneOptions } from '@/lib/format';
import { useT } from '@/lib/i18n/i18n-provider';
import { LOCALES, type Locale, isLocale } from '@/lib/i18n/locales';
import { LANGUAGE_LABEL_KEYS, ROLE_LABEL_KEYS } from '@/lib/labels';
import { boundedText } from '@/lib/validation';

interface ProfileValues {
  name: string;
  locale: Locale;
  timezone: string;
}

/** Name, language and time zone of the signed-in person, with their read-only account details. */
export function ProfileForm() {
  const t = useT();
  const user = useCurrentUser();
  const { replaceUser } = useAuth();
  const zones = useMemo(() => timeZoneOptions(user.timezone), [user.timezone]);

  const schema = useMemo(
    () =>
      z.object({
        name: boundedText(1, 120, t('validation.nameLength')),
        locale: z.enum(LOCALES),
        timezone: z.string().min(1, t('validation.timezone')),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: { name: user.name, locale: user.locale, timezone: user.timezone },
  });

  const save = useMutation({
    mutationFn: (values: ProfileValues) => updateMe(values),
    onSuccess: (updated) => {
      replaceUser(updated);
      form.reset({ name: updated.name, locale: updated.locale, timezone: updated.timezone });
      toast.success(t('profile.saved'));
    },
    onError: (error) => toast.error(t(errorMessageKey(error))),
  });

  const nameError = form.formState.errors.name?.message;
  const timezoneError = form.formState.errors.timezone?.message;

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('profile.title')}</CardTitle>
        <CardDescription>{t('profile.description')}</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-6">
        <dl className="grid gap-4 text-sm sm:grid-cols-2">
          <DetailItem label={t('profile.email')} value={user.email} />
          <DetailItem label={t('profile.role')} value={t(ROLE_LABEL_KEYS[user.role])} />
          {user.client_name ? (
            <DetailItem label={t('profile.client')} value={user.client_name} />
          ) : null}
        </dl>
        <form
          noValidate
          className="flex flex-col gap-4"
          onSubmit={form.handleSubmit((values) => save.mutate(values))}
        >
          <div className="flex flex-col gap-2">
            <Label htmlFor="profile-name">{t('profile.name')}</Label>
            <Input
              id="profile-name"
              autoComplete="name"
              className="max-w-md"
              aria-invalid={nameError ? true : undefined}
              aria-describedby={nameError ? 'profile-name-error' : undefined}
              {...form.register('name')}
            />
            <FieldError id="profile-name-error" message={nameError} />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="profile-locale">{t('profile.language')}</Label>
            <Controller
              control={form.control}
              name="locale"
              render={({ field }) => (
                <Select
                  value={field.value}
                  onValueChange={(value) => {
                    if (isLocale(value)) {
                      field.onChange(value);
                    }
                  }}
                >
                  <SelectTrigger id="profile-locale" className="w-full sm:w-64">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {LOCALES.map((item) => (
                      <SelectItem key={item} value={item}>
                        {t(LANGUAGE_LABEL_KEYS[item])}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="profile-timezone">{t('profile.timezone')}</Label>
            <Controller
              control={form.control}
              name="timezone"
              render={({ field }) => (
                <Select value={field.value} onValueChange={field.onChange}>
                  <SelectTrigger id="profile-timezone" className="w-full sm:w-80">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent className="max-h-72">
                    {zones.map((zone) => (
                      <SelectItem key={zone} value={zone}>
                        {zone}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            />
            <FieldError id="profile-timezone-error" message={timezoneError} />
          </div>
          <div>
            <Button type="submit" disabled={save.isPending}>
              {save.isPending ? t('common.saving') : t('common.save')}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}
