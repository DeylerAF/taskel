'use client';

import Link from 'next/link';
import { ChevronLeft, ChevronRight, Pencil, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { ConfirmAction } from '@/components/common/confirm-action';
import { PageHeader } from '@/components/common/page-header';
import { type EntryTarget, TimeEntryDialog } from '@/components/time/time-entry-dialog';
import { Badge } from '@/components/ui/badge';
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
import { useTaskSheet } from '@/hooks/use-task-sheet';
import { useDeleteTimeEntry, useTimeEntries } from '@/hooks/use-time';
import { useUsers } from '@/hooks/use-users';
import { errorMessageKey } from '@/lib/api/errors';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDay, formatDuration, formatWeekday, todayIn } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { addDays, startOfWeek, weekDays } from '@/lib/week';
import type { TimeEntryDto } from '@/types/api';

/** Entries a week may hold on screen: the server's largest page. A week above it says so. */
const WEEK_LIMIT = 200;

/**
 * `/time/`: the weekly timesheet (docs/milestones/M2-work-and-mcp.md, App). The week runs Monday to Sunday in the zone of
 * the caller, and the entries group by the `work_date` the server returns, never by a day worked out here. Each person
 * writes their own entries; the others' take permissions of their own (docs/permissions.md). Renders inside a `<Suspense>` boundary (static export).
 */
export function TimesheetPanel() {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const sheet = useTaskSheet();
  const [weekStart, setWeekStart] = useState(() => startOfWeek(todayIn(viewer.timezone)));
  const [personId, setPersonId] = useState(viewer.id);
  const [target, setTarget] = useState<EntryTarget | null>(null);

  const days = weekDays(weekStart);
  const weekEnd = days[6];
  const today = todayIn(viewer.timezone);
  const isSelf = personId === viewer.id;
  const can = useCan();
  const canEdit = can(isSelf ? 'tasks_work' : 'time_manage');
  const seesOthers = can('reports_view') || can('time_manage');
  const personFor = isSelf ? null : personId;

  const entries = useTimeEntries({
    user_id: personId,
    from: weekStart,
    to: weekEnd,
    limit: WEEK_LIMIT,
  });
  const people = useUsers({ kind: 'staff', active: true, limit: 200 });
  const remove = useDeleteTimeEntry();

  const items = entries.data?.items ?? [];
  const byDay = new Map<string, TimeEntryDto[]>();
  for (const entry of items) {
    byDay.set(entry.work_date, [...(byDay.get(entry.work_date) ?? []), entry]);
  }

  function removeEntry(entry: TimeEntryDto) {
    remove.mutate(entry.id, {
      onSuccess: () => toast.success(t('timesheet.deleted')),
      onError: (error) => toast.error(t(errorMessageKey(error))),
    });
  }

  return (
    <div className="flex w-full flex-col gap-6">
      <PageHeader
        title={t('timesheet.title')}
        description={t('timesheet.description')}
        actions={
          canEdit ? (
            <Button
              onClick={() =>
                setTarget({
                  mode: 'create',
                  date: days.includes(today) ? today : weekStart,
                  personId: personFor,
                })
              }
            >
              <Plus aria-hidden="true" />
              {t('timesheet.add')}
            </Button>
          ) : null
        }
      />

      <div className="flex flex-col gap-4 lg:flex-row lg:items-end lg:justify-between">
        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="icon-sm"
            aria-label={t('timesheet.previousWeek')}
            onClick={() => setWeekStart(addDays(weekStart, -7))}
          >
            <ChevronLeft aria-hidden="true" />
          </Button>
          <Button variant="outline" size="sm" onClick={() => setWeekStart(startOfWeek(today))}>
            {t('timesheet.thisWeek')}
          </Button>
          <Button
            variant="outline"
            size="icon-sm"
            aria-label={t('timesheet.nextWeek')}
            onClick={() => setWeekStart(addDays(weekStart, 7))}
          >
            <ChevronRight aria-hidden="true" />
          </Button>
          <p className="ml-2 text-sm font-medium">
            {t('timesheet.weekRange', {
              from: formatDay(weekStart, locale),
              to: formatDay(weekEnd, locale),
            })}
          </p>
        </div>

        {seesOthers ? (
          <div className="flex flex-col gap-2 lg:w-72">
            <Label htmlFor="timesheet-person">{t('time.person')}</Label>
            <Select value={personId} onValueChange={setPersonId}>
              <SelectTrigger id="timesheet-person" className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {people.data ? (
                  people.data.items
                    .filter((user) => user.is_active)
                    .map((user) => (
                      <SelectItem key={user.id} value={user.id}>
                        {user.id === viewer.id
                          ? t('timesheet.personYou', { name: user.name })
                          : user.name}
                      </SelectItem>
                    ))
                ) : (
                  <SelectItem value={viewer.id}>{viewer.name}</SelectItem>
                )}
              </SelectContent>
            </Select>
          </div>
        ) : null}
      </div>

      {canEdit ? null : <p className="text-sm text-muted-foreground">{t('timesheet.readOnly')}</p>}

      {entries.isPending ? <Skeleton className="h-64 w-full" /> : null}
      {entries.isError ? (
        <p role="alert" className="text-sm text-destructive">
          {t(errorMessageKey(entries.error))}
        </p>
      ) : null}

      {entries.isSuccess ? (
        <div className="flex flex-col gap-3">
          <p className="text-sm font-medium">
            {t('timesheet.weekTotal', { total: formatDuration(entries.data.total_minutes, t) })}
          </p>
          {entries.data.total > items.length ? (
            <p className="text-sm text-muted-foreground">
              {t('timesheet.truncated', { shown: items.length, total: entries.data.total })}
            </p>
          ) : null}

          <div className="overflow-hidden rounded-lg border border-border">
            {days.map((day) => {
              const dayEntries = byDay.get(day) ?? [];
              const headingId = `timesheet-day-${day}`;
              const dayLabel = formatDay(day, locale);
              return (
                <section
                  key={day}
                  aria-labelledby={headingId}
                  data-day={day}
                  className="border-b border-border last:border-b-0"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 bg-muted/40 px-4 py-2">
                    <h2 id={headingId} className="text-sm font-semibold">
                      {formatWeekday(day, locale)}{' '}
                      <span className="font-normal text-muted-foreground">{dayLabel}</span>
                    </h2>
                    <div className="flex items-center gap-2 text-sm">
                      <span className="tabular-nums">
                        {formatDuration(minutesOf(dayEntries), t)}
                      </span>
                      {canEdit ? (
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          aria-label={t('timesheet.addOn', { day: dayLabel })}
                          onClick={() =>
                            setTarget({ mode: 'create', date: day, personId: personFor })
                          }
                        >
                          <Plus aria-hidden="true" />
                        </Button>
                      ) : null}
                    </div>
                  </div>
                  {dayEntries.length === 0 ? (
                    <p className="px-4 py-3 text-sm text-muted-foreground">
                      {t('timesheet.noEntries')}
                    </p>
                  ) : (
                    <ul className="divide-y divide-border">
                      {dayEntries.map((entry) => (
                        <EntryRow
                          key={entry.id}
                          entry={entry}
                          hrefFor={sheet.hrefFor}
                          canEdit={canEdit}
                          deleting={remove.isPending && remove.variables === entry.id}
                          onEdit={() => setTarget({ mode: 'edit', entry })}
                          onDelete={() => removeEntry(entry)}
                        />
                      ))}
                    </ul>
                  )}
                </section>
              );
            })}
          </div>
        </div>
      ) : null}

      <TimeEntryDialog target={target} onClose={() => setTarget(null)} />
    </div>
  );
}

/** One entry of a day: its task (a link to the side sheet), its note, its duration and, when allowed, its actions. */
function EntryRow({
  entry,
  hrefFor,
  canEdit,
  deleting,
  onEdit,
  onDelete,
}: {
  entry: TimeEntryDto;
  hrefFor: (key: string) => string;
  canEdit: boolean;
  deleting: boolean;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const t = useT();

  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3">
      <div className="flex min-w-0 flex-1 basis-56 flex-col gap-0.5">
        <Link
          href={hrefFor(entry.task_key)}
          className="flex min-w-0 items-center gap-2 text-sm font-medium hover:underline"
        >
          <span className="shrink-0 font-mono text-xs">{entry.task_key}</span>
          <span className="truncate">{entry.task_title}</span>
        </Link>
        {entry.note ? (
          <span className="truncate text-xs text-muted-foreground" title={entry.note}>
            {entry.note}
          </span>
        ) : null}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {entry.running ? <Badge variant="secondary">{t('time.runningEntry')}</Badge> : null}
        {entry.billable ? null : <Badge variant="outline">{t('timesheet.notBillable')}</Badge>}
        {entry.running ? null : (
          <span className="whitespace-nowrap text-sm tabular-nums">
            {formatDuration(entry.minutes ?? 0, t)}
          </span>
        )}
        {canEdit ? (
          <>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={t('timesheet.editEntry', { key: entry.task_key })}
              onClick={onEdit}
            >
              <Pencil aria-hidden="true" />
            </Button>
            <ConfirmAction
              trigger={
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={t('timesheet.deleteEntry', { key: entry.task_key })}
                  disabled={deleting}
                >
                  <Trash2 aria-hidden="true" />
                </Button>
              }
              title={t('timesheet.deleteTitle')}
              description={t('timesheet.deleteDescription')}
              confirmLabel={t('common.delete')}
              onConfirm={onDelete}
            />
          </>
        ) : null}
      </div>
    </li>
  );
}

/** The whole minutes of the finished entries of a day. A running entry has no minutes yet and adds none. */
function minutesOf(entries: TimeEntryDto[]): number {
  return entries.reduce((sum, entry) => sum + (entry.minutes ?? 0), 0);
}
