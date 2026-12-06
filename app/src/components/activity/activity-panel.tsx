'use client';

import { useState } from 'react';
import { PageHeader } from '@/components/common/page-header';
import { ActivityList } from '@/components/activity/activity-list';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { Skeleton } from '@/components/ui/skeleton';
import { useActivity } from '@/hooks/use-activity';
import { useUsers } from '@/hooks/use-users';
import { errorMessageKey } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { ACTIVITY_ENTITY_TYPES } from '@/lib/work';
import { CHANNEL_LABEL_KEYS, ENTITY_TYPE_LABEL_KEYS } from '@/lib/labels';
import { isOneOf } from '@/lib/validation';
import type { Via } from '@/types/api';

const CHANNELS: readonly Via[] = ['web', 'desktop', 'api', 'mcp', 'assistant', 'system'];

/** `/activity/`: the activity feed of the staff, with filters by object type, person and channel. */
export function ActivityPanel() {
  const t = useT();
  const [entityType, setEntityType] = useState('all');
  const [actorId, setActorId] = useState('all');
  const [channel, setChannel] = useState('all');

  const feed = useActivity({
    entity_type: entityType === 'all' ? undefined : entityType,
    actor_id: actorId === 'all' ? undefined : actorId,
    via: isOneOf(CHANNELS, channel) ? channel : undefined,
  });
  const people = useUsers({ kind: 'staff', limit: 200 });

  const rows = feed.data?.pages.flatMap((page) => page.items) ?? [];
  const total = feed.data?.pages[0]?.total ?? 0;

  return (
    <div className="flex w-full flex-col gap-6">
      <PageHeader title={t('activity.title')} description={t('activity.description')} />

      <div className="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-end">
        <div className="flex flex-col gap-2">
          <Label htmlFor="activity-entity">{t('activity.entityType')}</Label>
          <Select value={entityType} onValueChange={setEntityType}>
            <SelectTrigger id="activity-entity" className="w-full sm:w-52">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('activity.allEntities')}</SelectItem>
              {ACTIVITY_ENTITY_TYPES.map((type) => {
                const key = ENTITY_TYPE_LABEL_KEYS[type];
                return (
                  <SelectItem key={type} value={type}>
                    {key ? t(key) : type}
                  </SelectItem>
                );
              })}
            </SelectContent>
          </Select>
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="activity-person">{t('activity.person')}</Label>
          <Select value={actorId} onValueChange={setActorId}>
            <SelectTrigger id="activity-person" className="w-full sm:w-56">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('activity.allPeople')}</SelectItem>
              {(people.data?.items ?? []).map((user) => (
                <SelectItem key={user.id} value={user.id}>
                  {user.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="activity-channel">{t('activity.channel')}</Label>
          <Select value={channel} onValueChange={setChannel}>
            <SelectTrigger id="activity-channel" className="w-full sm:w-48">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t('activity.allChannels')}</SelectItem>
              {CHANNELS.map((item) => (
                <SelectItem key={item} value={item}>
                  {t(CHANNEL_LABEL_KEYS[item])}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      </div>

      {feed.isPending ? <Skeleton className="h-48 w-full" /> : null}
      {feed.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {t(errorMessageKey(feed.error))}
        </p>
      ) : null}
      {feed.isSuccess && rows.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('activity.empty')}</p>
      ) : null}
      {feed.isSuccess && rows.length > 0 ? <ActivityList items={rows} showObject /> : null}
      {feed.isSuccess && feed.hasNextPage ? (
        <div className="flex flex-col items-start gap-2">
          <p className="text-sm text-muted-foreground">
            {t('common.limitNotice', { shown: rows.length, total })}
          </p>
          <Button
            variant="outline"
            disabled={feed.isFetchingNextPage}
            onClick={() => {
              void feed.fetchNextPage();
            }}
          >
            {t('common.loadMore')}
          </Button>
        </div>
      ) : null}
    </div>
  );
}
