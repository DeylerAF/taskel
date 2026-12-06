'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo, useState } from 'react';
import { Controller, useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { FieldError } from '@/components/common/field-error';
import { SwitchField } from '@/components/common/switch-field';
import { TaskPicker } from '@/components/time/task-picker';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import { useLogTime, useUpdateTimeEntry } from '@/hooks/use-time';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { formatClockTime } from '@/lib/format';
import { type Translate, useT } from '@/lib/i18n/i18n-provider';
import { z } from '@/lib/zod';
import type { CreateTimeEntry, TaskDto, TimeEntryDto, UpdateTimeEntry } from '@/types/api';

const DAY_PATTERN = /^\d{4}-\d{2}-\d{2}$/;
const TIME_PATTERN = /^([01]\d|2[0-3]):[0-5]\d$/;

/**
 * What the dialog writes: a new entry on a day, for the caller (`personId` null) or for a team member an admin names, or a
 * change to an existing entry.
 */
export type EntryTarget =
  { mode: 'create'; date: string; personId: string | null } | { mode: 'edit'; entry: TimeEntryDto };

interface TimeEntryDialogProps {
  target: EntryTarget | null;
  onClose: () => void;
}

interface EntryValues {
  task: string;
  date: string;
  minutes: string;
  start_time: string;
  note: string;
  billable: boolean;
}

/**
 * Adds, changes or corrects one time entry of the timesheet (docs/milestones/M2-work-and-mcp.md, App). A running timer
 * takes only its task, its note and billable (the server refuses the rest), so the form shows only those fields for it.
 */
export function TimeEntryDialog({ target, onClose }: TimeEntryDialogProps) {
  const t = useT();
  const editing = target?.mode === 'edit';

  return (
    <Dialog
      open={target !== null}
      onOpenChange={(open) => {
        if (!open) {
          onClose();
        }
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{editing ? t('timesheet.editTitle') : t('timesheet.addTitle')}</DialogTitle>
          <DialogDescription>
            {editing ? t('timesheet.editDescription') : t('time.logDescription')}
          </DialogDescription>
        </DialogHeader>
        {target ? (
          <EntryForm
            key={target.mode === 'edit' ? target.entry.id : `new-${target.date}-${target.personId}`}
            target={target}
            onDone={onClose}
          />
        ) : null}
      </DialogContent>
    </Dialog>
  );
}

/** The rules the form checks before it sends anything; the server checks them again. */
function useEntrySchema(running: boolean, editing: boolean) {
  const t = useT();
  return useMemo(
    () =>
      z
        .object({
          task: z.string().min(1, t('timesheet.taskRequired')),
          date: z.string(),
          minutes: z.string(),
          start_time: z.string(),
          note: z.string().max(2000, t('time.noteTooLong')),
          billable: z.boolean(),
        })
        .superRefine((values, ctx) => {
          if (running) {
            return;
          }
          if (!DAY_PATTERN.test(values.date)) {
            ctx.addIssue({ code: 'custom', path: ['date'], message: t('time.dateRequired') });
          }
          const minutes = Number(values.minutes);
          if (!/^\d+$/.test(values.minutes) || minutes < 1 || minutes > 1440) {
            ctx.addIssue({ code: 'custom', path: ['minutes'], message: t('time.minutesRange') });
          }
          // A change keeps the start time shown, so it is required there; a new entry may leave it to the default.
          const startOk = editing
            ? TIME_PATTERN.test(values.start_time)
            : values.start_time === '' || TIME_PATTERN.test(values.start_time);
          if (!startOk) {
            ctx.addIssue({
              code: 'custom',
              path: ['start_time'],
              message: t('time.startTimeInvalid'),
            });
          }
        }),
    [t, running, editing],
  );
}

function EntryForm({ target, onDone }: { target: EntryTarget; onDone: () => void }) {
  const t = useT();
  const entry = target.mode === 'edit' ? target.entry : null;
  const running = entry?.running ?? false;
  const editing = entry !== null;
  // The start time the entry shows in its own zone: it is sent only when the person changes it.
  const shownStart =
    entry && !entry.running ? formatClockTime(entry.started_at, entry.timezone) : '';
  const schema = useEntrySchema(running, editing);
  const create = useLogTime();
  const update = useUpdateTimeEntry();
  const [selected, setSelected] = useState<{ key: string; title: string } | null>(
    entry ? { key: entry.task_key, title: entry.task_title } : null,
  );
  const [choosing, setChoosing] = useState(entry === null);

  const defaultValues: EntryValues =
    target.mode === 'edit'
      ? {
          task: target.entry.task_key,
          date: target.entry.work_date,
          minutes: target.entry.minutes === null ? '' : String(target.entry.minutes),
          start_time: shownStart,
          note: target.entry.note,
          billable: target.entry.billable,
        }
      : { task: '', date: target.date, minutes: '', start_time: '', note: '', billable: true };

  const form = useForm({ resolver: zodResolver(schema), defaultValues });
  const errors = form.formState.errors;
  const pending = create.isPending || update.isPending;

  function chooseTask(task: TaskDto) {
    setSelected({ key: task.key, title: task.title });
    form.setValue('task', task.key, { shouldValidate: true, shouldDirty: true });
    setChoosing(false);
  }

  const onSubmit = form.handleSubmit((values) => {
    if (target.mode === 'create') {
      const body: CreateTimeEntry = {
        task: values.task,
        date: values.date,
        minutes: Number(values.minutes),
        start_time: values.start_time === '' ? null : values.start_time,
        note: values.note.trim() === '' ? null : values.note.trim(),
        billable: values.billable,
        user_id: target.personId,
      };
      create.mutate(body, {
        onSuccess: () => {
          toast.success(t('time.logged'));
          onDone();
        },
        onError: (error) => toast.error(failureMessage(error, t)),
      });
      return;
    }

    const body = changesOf(target.entry, values, shownStart);
    if (Object.keys(body).length === 0) {
      onDone();
      return;
    }
    update.mutate(
      { id: target.entry.id, body },
      {
        onSuccess: () => {
          toast.success(t('timesheet.saved'));
          onDone();
        },
        onError: (error) => toast.error(failureMessage(error, t)),
      },
    );
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div role="group" aria-labelledby="time-entry-task-title" className="flex flex-col gap-2">
        <span id="time-entry-task-title" className="text-sm font-medium">
          {t('timesheet.taskLabel')}
        </span>
        {selected && !choosing ? (
          <div className="flex items-center justify-between gap-3 rounded-md border border-border px-3 py-2 text-sm">
            <span className="flex min-w-0 items-center gap-2">
              <span className="shrink-0 font-mono text-xs font-medium">{selected.key}</span>
              <span className="truncate">{selected.title}</span>
            </span>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={pending}
              onClick={() => setChoosing(true)}
            >
              {t('timesheet.changeTask')}
            </Button>
          </div>
        ) : (
          <TaskPicker idPrefix="time-entry" disabled={pending} onPick={chooseTask} />
        )}
        <FieldError id="time-entry-task-error" message={errors.task?.message} />
      </div>

      {running ? (
        <p className="text-sm text-muted-foreground">{t('timesheet.runningHint')}</p>
      ) : (
        <div className="grid gap-4 sm:grid-cols-3">
          <div className="flex flex-col gap-2">
            <Label htmlFor="time-entry-date">{t('time.date')}</Label>
            <Input
              id="time-entry-date"
              type="date"
              aria-invalid={errors.date ? true : undefined}
              aria-describedby={errors.date ? 'time-entry-date-error' : undefined}
              {...form.register('date')}
            />
            <FieldError id="time-entry-date-error" message={errors.date?.message} />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="time-entry-minutes">{t('time.minutes')}</Label>
            <Input
              id="time-entry-minutes"
              type="number"
              inputMode="numeric"
              min={1}
              max={1440}
              aria-invalid={errors.minutes ? true : undefined}
              aria-describedby={
                errors.minutes ? 'time-entry-minutes-error' : 'time-entry-minutes-hint'
              }
              {...form.register('minutes')}
            />
            {errors.minutes ? (
              <FieldError id="time-entry-minutes-error" message={errors.minutes.message} />
            ) : (
              <p id="time-entry-minutes-hint" className="text-xs text-muted-foreground">
                {t('time.minutesHint')}
              </p>
            )}
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="time-entry-start">
              {editing ? t('timesheet.startTime') : t('time.startTime')}
            </Label>
            <Input
              id="time-entry-start"
              type="time"
              aria-invalid={errors.start_time ? true : undefined}
              aria-describedby={
                errors.start_time ? 'time-entry-start-error' : 'time-entry-start-hint'
              }
              {...form.register('start_time')}
            />
            {errors.start_time ? (
              <FieldError id="time-entry-start-error" message={errors.start_time.message} />
            ) : (
              <p id="time-entry-start-hint" className="text-xs text-muted-foreground">
                {editing ? t('timesheet.startTimeHint') : t('time.startTimeHint')}
              </p>
            )}
          </div>
        </div>
      )}

      <div className="flex flex-col gap-2">
        <Label htmlFor="time-entry-note">{t('time.note')}</Label>
        <Textarea
          id="time-entry-note"
          className="min-h-20"
          aria-invalid={errors.note ? true : undefined}
          aria-describedby={errors.note ? 'time-entry-note-error' : undefined}
          {...form.register('note')}
        />
        <FieldError id="time-entry-note-error" message={errors.note?.message} />
      </div>

      <Controller
        control={form.control}
        name="billable"
        render={({ field }) => (
          <SwitchField
            id="time-entry-billable"
            label={t('time.billable')}
            hint={t('time.billableHint')}
            checked={field.value}
            disabled={pending}
            onCheckedChange={field.onChange}
          />
        )}
      />

      <DialogFooter>
        <Button type="button" variant="outline" disabled={pending} onClick={onDone}>
          {t('common.cancel')}
        </Button>
        <Button type="submit" disabled={pending}>
          {pending ? t('common.saving') : editing ? t('common.save') : t('timesheet.addSubmit')}
        </Button>
      </DialogFooter>
    </form>
  );
}

/**
 * The fields the person changed, and only those: a `PATCH` changes what it names. A running timer takes its task, note and
 * billable flag only, so its time fields are never added.
 */
function changesOf(entry: TimeEntryDto, values: EntryValues, shownStart: string): UpdateTimeEntry {
  const body: UpdateTimeEntry = {};
  if (values.task !== entry.task_key) {
    body.task = values.task;
  }
  if (values.note.trim() !== entry.note.trim()) {
    body.note = values.note.trim();
  }
  if (values.billable !== entry.billable) {
    body.billable = values.billable;
  }
  if (!entry.running) {
    if (values.date !== entry.work_date) {
      body.date = values.date;
    }
    if (Number(values.minutes) !== entry.minutes) {
      body.minutes = Number(values.minutes);
    }
    if (values.start_time !== shownStart) {
      body.start_time = values.start_time;
    }
  }
  return body;
}

/** The sentence for a failed save. A `conflict` on a time entry means its project is archived. */
function failureMessage(error: unknown, t: Translate): string {
  if (error instanceof ApiError && error.code === 'conflict') {
    return t('timesheet.archivedConflict');
  }
  return t(errorMessageKey(error));
}
