'use client';

import { Plus } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { ProfileForm, type ProfileDraft } from '@/components/administration/profile-form';
import { ConfirmAction } from '@/components/common/confirm-action';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Skeleton } from '@/components/ui/skeleton';
import { useDeleteProfile, useProfiles } from '@/hooks/use-profiles';
import { errorMessageKey, errorMessageKeyWith } from '@/lib/api/errors';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import { PERMISSION_LABEL_KEYS, profileName } from '@/lib/permissions';
import type { ProfileDto } from '@/types/api';

/**
 * `/settings/administration/profiles/`: what each kind of person of the team may do (docs/permissions.md). The ones that come with
 * Taskel do not change; a copy does. Nobody changes the profile they hold, or one that allows more than theirs.
 */
export function ProfilesPanel() {
  const t = useT();
  const can = useCan();
  const viewer = useCurrentUser();
  const profiles = useProfiles();
  const remove = useDeleteProfile();
  const [draft, setDraft] = useState<ProfileDraft | null>(null);

  const copy = (profile: ProfileDto): ProfileDraft => ({
    id: null,
    name: t('profiles.copyName', { name: profileName(profile, t) }),
    permissions: profile.permissions,
  });

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('profiles.title')}</CardTitle>
        <CardDescription>{t('profiles.description')}</CardDescription>
        <CardAction>
          <Button onClick={() => setDraft({ id: null, name: '', permissions: [] })}>
            <Plus aria-hidden="true" />
            {t('profiles.add')}
          </Button>
        </CardAction>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {profiles.isPending ? <Skeleton className="h-48 w-full" /> : null}
        {profiles.isError ? (
          <p role="alert" className="text-sm text-destructive">
            {t(errorMessageKey(profiles.error))}
          </p>
        ) : null}
        {profiles.isSuccess ? (
          <ul className="flex flex-col divide-y divide-border">
            {profiles.data.items.map((profile) => {
              const name = profileName(profile, t);
              const within = profile.permissions.every(can);
              const changeable =
                within && profile.builtin === null && profile.id !== viewer.access?.profile_id;
              return (
                <li
                  key={profile.id}
                  aria-label={name}
                  className="flex flex-col gap-3 py-4 first:pt-0 last:pb-0"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-base font-medium break-words">{name}</span>
                    {profile.builtin === null ? null : (
                      <Badge variant="outline">{t('profiles.ready')}</Badge>
                    )}
                    <span className="text-sm text-muted-foreground">
                      {t(profile.people === 1 ? 'profiles.peopleOne' : 'profiles.people', {
                        count: profile.people,
                      })}
                    </span>
                  </div>
                  <p className="text-sm text-muted-foreground">
                    {profile.permissions.length === 0
                      ? t('profiles.onlyReads')
                      : profile.permissions
                          .map((permission) => t(PERMISSION_LABEL_KEYS[permission]))
                          .join(' · ')}
                  </p>
                  {within ? (
                    <div className="flex flex-wrap gap-2">
                      {changeable ? (
                        <Button
                          variant="outline"
                          size="sm"
                          onClick={() =>
                            setDraft({
                              id: profile.id,
                              name: profile.name,
                              permissions: profile.permissions,
                            })
                          }
                        >
                          {t('common.edit')}
                        </Button>
                      ) : null}
                      <Button variant="outline" size="sm" onClick={() => setDraft(copy(profile))}>
                        {t('profiles.copy')}
                      </Button>
                      {changeable && profile.people === 0 ? (
                        <ConfirmAction
                          trigger={
                            <Button variant="outline" size="sm" disabled={remove.isPending}>
                              {t('common.delete')}
                            </Button>
                          }
                          title={t('profiles.deleteTitle', { name })}
                          description={t('profiles.deleteDescription')}
                          confirmLabel={t('common.delete')}
                          onConfirm={() =>
                            remove.mutate(profile.id, {
                              onSuccess: () => toast.success(t('profiles.deleted')),
                              onError: (error) =>
                                toast.error(
                                  t(errorMessageKeyWith(error, { conflict: 'profiles.inUse' })),
                                ),
                            })
                          }
                        />
                      ) : null}
                    </div>
                  ) : null}
                </li>
              );
            })}
          </ul>
        ) : null}
      </CardContent>
      <Dialog open={draft !== null} onOpenChange={(next) => (next ? undefined : setDraft(null))}>
        <DialogContent className="max-h-[90vh] overflow-y-auto">
          {draft ? (
            <>
              <DialogHeader>
                <DialogTitle>
                  {t(draft.id ? 'profiles.editTitle' : 'profiles.addTitle')}
                </DialogTitle>
                <DialogDescription>{t('profiles.formDescription')}</DialogDescription>
              </DialogHeader>
              <ProfileForm draft={draft} onSaved={() => setDraft(null)} />
            </>
          ) : null}
        </DialogContent>
      </Dialog>
    </Card>
  );
}
