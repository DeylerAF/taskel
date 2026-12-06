'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo } from 'react';
import { useForm, Controller } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { FieldError } from '@/components/common/field-error';
import { SwitchField } from '@/components/common/switch-field';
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
import { useLogTime } from '@/hooks/use-time';
import { useCurrentUser } from '@/lib/auth/auth-provider';
import { errorMessageKey } from '@/lib/api/errors';
import { todayIn } from '@/lib/format';
import { useT } from '@/lib/i18n/i18n-provider';
import type { CreateTimeEntry } from '@/types/api';

interface LogTimeDialogProps {
  taskKey: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/**
 * Logs time that was already worked on a task: a day, a number of minutes and, optionally, the start time. The entry
 * takes the time zone of the profile (docs/SPEC.md section 3, the time rules).
 */
export function LogTimeDialog({ taskKey, open, onOpenChange }: LogTimeDialogProps) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('time.logTitle', { key: taskKey })}</DialogTitle>
          <DialogDescription>{t('time.logDescription')}</DialogDescription>
        </DialogHeader>
        {open ? <LogTimeForm taskKey={taskKey} onDone={() => onOpenChange(false)} /> : null}
      </DialogContent>
    </Dialog>
  );
}

function LogTimeForm({ taskKey, onDone }: { taskKey: string; onDone: () => void }) {
  const t = useT();
  const viewer = useCurrentUser();
  const logTime = useLogTime();

  const schema = useMemo(
    () =>
      z.object({
        date: z.string().regex(/^\d{4}-\d{2}-\d{2}$/, t('time.dateRequired')),
        minutes: z
          .string()
          .refine(
            (value) => /^\d+$/.test(value) && Number(value) >= 1 && Number(value) <= 1440,
            t('time.minutesRange'),
          ),
        start_time: z
          .string()
          .refine(
            (value) => value === '' || /^([01]\d|2[0-3]):[0-5]\d$/.test(value),
            t('time.startTimeInvalid'),
          ),
        note: z.string().max(2000, t('time.noteTooLong')),
        billable: z.boolean(),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: {
      date: todayIn(viewer.timezone),
      minutes: '',
      start_time: '',
      note: '',
      billable: true,
    },
  });
  const errors = form.formState.errors;

  const onSubmit = form.handleSubmit((values) => {
    const body: CreateTimeEntry = {
      task: taskKey,
      date: values.date,
      minutes: Number(values.minutes),
      start_time: values.start_time === '' ? null : values.start_time,
      note: values.note.trim() === '' ? null : values.note.trim(),
      billable: values.billable,
    };
    logTime.mutate(body, {
      onSuccess: () => {
        toast.success(t('time.logged'));
        onDone();
      },
      onError: (error) => toast.error(t(errorMessageKey(error))),
    });
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="grid gap-4 sm:grid-cols-2">
        <div className="flex flex-col gap-2">
          <Label htmlFor="log-time-date">{t('time.date')}</Label>
          <Input
            id="log-time-date"
            type="date"
            aria-invalid={errors.date ? true : undefined}
            aria-describedby={errors.date ? 'log-time-date-error' : undefined}
            {...form.register('date')}
          />
          <FieldError id="log-time-date-error" message={errors.date?.message} />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="log-time-minutes">{t('time.minutes')}</Label>
          <Input
            id="log-time-minutes"
            type="number"
            inputMode="numeric"
            min={1}
            max={1440}
            aria-invalid={errors.minutes ? true : undefined}
            aria-describedby={errors.minutes ? 'log-time-minutes-error' : 'log-time-minutes-hint'}
            {...form.register('minutes')}
          />
          {errors.minutes ? (
            <FieldError id="log-time-minutes-error" message={errors.minutes.message} />
          ) : (
            <p id="log-time-minutes-hint" className="text-xs text-muted-foreground">
              {t('time.minutesHint')}
            </p>
          )}
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="log-time-start">{t('time.startTime')}</Label>
          <Input
            id="log-time-start"
            type="time"
            aria-invalid={errors.start_time ? true : undefined}
            aria-describedby={errors.start_time ? 'log-time-start-error' : 'log-time-start-hint'}
            {...form.register('start_time')}
          />
          {errors.start_time ? (
            <FieldError id="log-time-start-error" message={errors.start_time.message} />
          ) : (
            <p id="log-time-start-hint" className="text-xs text-muted-foreground">
              {t('time.startTimeHint')}
            </p>
          )}
        </div>
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="log-time-note">{t('time.note')}</Label>
        <Textarea id="log-time-note" className="min-h-20" {...form.register('note')} />
        <FieldError id="log-time-note-error" message={errors.note?.message} />
      </div>
      <Controller
        control={form.control}
        name="billable"
        render={({ field }) => (
          <SwitchField
            id="log-time-billable"
            label={t('time.billable')}
            hint={t('time.billableHint')}
            checked={field.value}
            onCheckedChange={field.onChange}
          />
        )}
      />
      <DialogFooter>
        <Button type="submit" disabled={logTime.isPending}>
          {logTime.isPending ? t('common.saving') : t('time.logSubmit')}
        </Button>
      </DialogFooter>
    </form>
  );
}
