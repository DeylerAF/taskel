'use client';

import { useState } from 'react';
import { toast } from 'sonner';
import { LogTimeDialog } from '@/components/time/log-time-dialog';
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Button, buttonVariants } from '@/components/ui/button';
import { Skeleton } from '@/components/ui/skeleton';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { useStartTimer, useStopTimer, useTimeEntries, useTimer } from '@/hooks/use-time';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { formatDay, formatDuration } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import type { TaskDetailDto } from '@/types/api';

/**
 * The time of a task: what is logged against its estimate, the timer (start here, or stop it when it runs here), a
 * manual entry, and the entries of every person, or only the caller's own (docs/permissions.md). A running timer on another task is switched only after the person
 * confirms (docs/milestones/M2-work-and-mcp.md, Rules: one running timer per user).
 */
export function TaskTime({ task, archived }: { task: TaskDetailDto; archived: boolean }) {
  const t = useT();
  const { locale } = useI18n();
  const timer = useTimer();
  const start = useStartTimer();
  const stop = useStopTimer();
  const viewer = useCurrentUser();
  const can = useCan();
  const canWork = can('tasks_work');
  const seesOthers = can('reports_view') || can('time_manage');
  const entries = useTimeEntries({
    task: task.key,
    user_id: seesOthers ? 'all' : viewer.id,
    limit: 50,
  });
  const [logging, setLogging] = useState(false);
  const [switching, setSwitching] = useState(false);

  const running = timer.data ?? null;
  const runningHere = running !== null && running.task_key === task.key;
  const runningElsewhere = running !== null && !runningHere ? running.task_key : null;

  function startHere(stopRunning: boolean) {
    start.mutate(
      { task: task.key, stop_running: stopRunning },
      {
        onSuccess: () => toast.success(t('tasks.timerStarted')),
        onError: (error) => {
          // The server refuses a second timer with `conflict`. The question is asked only when another timer runs.
          if (error instanceof ApiError && error.code === 'conflict' && runningElsewhere) {
            setSwitching(true);
            return;
          }
          toast.error(t(errorMessageKey(error)));
        },
      },
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-2 text-sm">
        <p>
          {task.estimate_minutes !== null
            ? t('tasks.loggedAgainst', {
                logged: formatDuration(task.logged_minutes, t),
                estimate: formatDuration(task.estimate_minutes, t),
              })
            : t('tasks.loggedOnly', { logged: formatDuration(task.logged_minutes, t) })}
          {' · '}
          {t(task.time.entries_count === 1 ? 'tasks.entriesCountOne' : 'tasks.entriesCount', {
            count: task.time.entries_count,
          })}
        </p>
        {task.time.running_users.length > 0 ? (
          <p className="text-muted-foreground">
            {t('tasks.runningNow', {
              names: task.time.running_users.map((user) => user.user_name).join(', '),
            })}
          </p>
        ) : null}
      </div>

      <div className="flex flex-wrap gap-2">
        {runningHere ? (
          <Button
            variant="outline"
            size="sm"
            disabled={stop.isPending}
            onClick={() =>
              stop.mutate(
                {},
                {
                  onSuccess: () => toast.success(t('tasks.timerStopped')),
                  onError: (error) => toast.error(t(errorMessageKey(error))),
                },
              )
            }
          >
            {t('tasks.stopTimer')}
          </Button>
        ) : canWork ? (
          <Button
            variant="outline"
            size="sm"
            disabled={archived || start.isPending || timer.isPending}
            onClick={() => startHere(false)}
          >
            {t('tasks.startTimer')}
          </Button>
        ) : null}
        {canWork ? (
          <Button variant="outline" size="sm" disabled={archived} onClick={() => setLogging(true)}>
            {t('tasks.logTime')}
          </Button>
        ) : null}
      </div>
      {archived ? (
        <p className="text-xs text-muted-foreground">{t('projects.archivedNotice')}</p>
      ) : null}

      {entries.isPending ? <Skeleton className="h-16 w-full" /> : null}
      {entries.isSuccess && entries.data.items.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('tasks.noTimeEntries')}</p>
      ) : null}
      {entries.isSuccess && entries.data.items.length > 0 ? (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{t('time.day')}</TableHead>
              <TableHead>{t('time.person')}</TableHead>
              <TableHead>{t('time.duration')}</TableHead>
              <TableHead>{t('time.note')}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {entries.data.items.map((entry) => (
              <TableRow key={entry.id}>
                <TableCell className="whitespace-nowrap">
                  {formatDay(entry.work_date, locale)}
                </TableCell>
                <TableCell>
                  <span className="block max-w-40 truncate" title={entry.user_name}>
                    {entry.user_name}
                  </span>
                </TableCell>
                <TableCell className="whitespace-nowrap">
                  {entry.running ? t('time.runningEntry') : formatDuration(entry.minutes ?? 0, t)}
                </TableCell>
                <TableCell>
                  <span className="block max-w-64 truncate" title={entry.note}>
                    {entry.note}
                  </span>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      ) : null}

      <LogTimeDialog taskKey={task.key} open={logging} onOpenChange={setLogging} />
      <AlertDialog open={switching} onOpenChange={setSwitching}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{t('tasks.timerSwitchTitle')}</AlertDialogTitle>
            <AlertDialogDescription>
              {t('tasks.timerSwitchDescription', { key: runningElsewhere ?? '' })}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{t('common.cancel')}</AlertDialogCancel>
            <AlertDialogAction
              className={buttonVariants({ variant: 'default' })}
              onClick={() => startHere(true)}
            >
              {t('tasks.timerSwitchConfirm')}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}
