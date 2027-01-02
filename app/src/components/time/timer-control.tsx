'use client';

import Link from 'next/link';
import { useQueryClient } from '@tanstack/react-query';
import { Play, Square } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';
import { TaskPicker } from '@/components/time/task-picker';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Skeleton } from '@/components/ui/skeleton';
import { useNow } from '@/hooks/use-now';
import { useTaskSheet } from '@/hooks/use-task-sheet';
import { useStartTimer, useStopTimer, useTimer } from '@/hooks/use-time';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { getProject } from '@/lib/api/projects';
import { getTimer } from '@/lib/api/time';
import { formatElapsed, instantMillis } from '@/lib/format';
import { useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import type { TaskDto, TimeEntryDto } from '@/types/api';

/**
 * The timer of the top bar, on every staff page (docs/milestones/M2-work-and-mcp.md, App). While the caller's timer runs
 * it shows the task, the elapsed time and a stop button; the elapsed time ticks on this device from `started_at`, so the
 * server is not asked again on every second. Otherwise it offers to start a timer on a task the caller picks. It renders
 * inside a `<Suspense>` boundary (static export).
 */
export function TimerControl() {
  const t = useT();
  const timer = useTimer();
  const start = useStartTimer();
  const stop = useStopTimer();
  const queryClient = useQueryClient();
  const canWork = useCan()('tasks_work');
  const [picking, setPicking] = useState(false);

  // The mutations live here, not in the running row: the row leaves the screen when the timer stops, and the
  // confirmation of that stop must still show.
  const running = timer.data ?? null;

  function stopRunning() {
    stop.mutate(
      {},
      {
        onSuccess: () => toast.success(t('tasks.timerStopped')),
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  }

  /**
   * Says why the server refused the start (M3-0): the project of the task is archived, or a timer already runs. The server
   * checks the project first, so the project is asked first. Its own texts are English and are never shown (docs/SPEC.md,
   * section 4): the sentence is chosen from what the server answers now, and the top bar shows the timer that runs.
   */
  async function explainRefusal(task: TaskDto) {
    try {
      const project = await queryClient.fetchQuery({
        queryKey: ['project', task.project_key],
        queryFn: () => getProject(task.project_key),
        staleTime: 0,
        retry: false,
      });
      if (project.is_archived) {
        toast.error(t('timer.refusedArchived'));
        return;
      }
      const current = await queryClient.fetchQuery({
        queryKey: ['timer'],
        queryFn: getTimer,
        staleTime: 0,
        retry: false,
      });
      if (current) {
        toast.error(t('timer.refusedRunning', { key: current.task_key }));
        return;
      }
    } catch {
      // The server could not be asked again: the general sentence below still says what was refused.
    }
    toast.error(t('timer.conflict'));
  }

  function startOn(task: TaskDto) {
    start.mutate(
      { task: task.key },
      {
        onSuccess: () => {
          toast.success(t('tasks.timerStarted'));
          setPicking(false);
        },
        onError: (error) => {
          if (error instanceof ApiError && error.code === 'conflict') {
            setPicking(false);
            void explainRefusal(task);
            return;
          }
          toast.error(t(errorMessageKey(error)));
        },
      },
    );
  }

  if (timer.isPending) {
    return <Skeleton className="h-8 w-24" />;
  }

  return (
    <>
      {running ? (
        <RunningTimer entry={running} stopping={stop.isPending} onStop={stopRunning} />
      ) : canWork ? (
        <Button
          variant="outline"
          size="sm"
          aria-label={t('tasks.startTimer')}
          onClick={() => setPicking(true)}
        >
          <Play aria-hidden="true" />
          <span className="hidden sm:inline">{t('tasks.startTimer')}</span>
        </Button>
      ) : null}
      <Dialog open={picking && running === null} onOpenChange={setPicking}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t('timer.pickTitle')}</DialogTitle>
            <DialogDescription>{t('timer.pickDescription')}</DialogDescription>
          </DialogHeader>
          {picking ? (
            <TaskPicker idPrefix="timer-pick" disabled={start.isPending} onPick={startOn} />
          ) : null}
        </DialogContent>
      </Dialog>
    </>
  );
}

/** The running timer: its task (a link to the task's side sheet), the elapsed time and the stop button. */
function RunningTimer({
  entry,
  stopping,
  onStop,
}: {
  entry: TimeEntryDto;
  stopping: boolean;
  onStop: () => void;
}) {
  const t = useT();
  const sheet = useTaskSheet();
  const now = useNow();
  const elapsedSeconds = (now - instantMillis(entry.started_at)) / 1000;

  return (
    <div
      role="group"
      aria-label={t('timer.label')}
      className="flex min-w-0 items-center gap-2 rounded-md border border-border py-1 pr-1 pl-3"
    >
      <Link
        href={sheet.hrefFor(entry.task_key)}
        aria-label={t('timer.openTask', { key: entry.task_key, title: entry.task_title })}
        className="flex min-w-0 items-center gap-2 text-sm hover:underline"
      >
        <span className="shrink-0 font-mono text-xs font-medium">{entry.task_key}</span>
        <span className="hidden min-w-0 max-w-48 truncate md:inline">{entry.task_title}</span>
      </Link>
      <span className="shrink-0 font-mono text-sm tabular-nums">
        {formatElapsed(elapsedSeconds)}
      </span>
      <Button
        variant="outline"
        size="icon-sm"
        aria-label={t('tasks.stopTimer')}
        disabled={stopping}
        onClick={onStop}
      >
        <Square aria-hidden="true" />
      </Button>
    </div>
  );
}
