'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo } from 'react';
import { Controller, useForm } from 'react-hook-form';
import { toast } from 'sonner';
import { z } from '@/lib/zod';
import { FieldError } from '@/components/common/field-error';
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';
import { useTaskSheet } from '@/hooks/use-task-sheet';
import { useCreateTask } from '@/hooks/use-tasks';
import { useUsers } from '@/hooks/use-users';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import {
  TASK_KIND_LABEL_KEYS,
  TASK_PRIORITY_LABEL_KEYS,
  TASK_STATUS_LABEL_KEYS,
} from '@/lib/labels';
import { TASK_KINDS, TASK_PRIORITIES, TASK_STATUSES } from '@/lib/work';
import { boundedText, isOneOf } from '@/lib/validation';
import type { CreateTask, TaskKind, TaskPriority, TaskStatus } from '@/types/api';

interface TaskFormDialogProps {
  projectKey: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/**
 * Creates a task in a project. The new task opens in its side sheet. The form starts with the defaults of the server
 * (`todo`, medium priority, a task of kind `task`), and the person changes what they need.
 */
export function TaskFormDialog({ projectKey, open, onOpenChange }: TaskFormDialogProps) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('tasks.createTitle')}</DialogTitle>
          <DialogDescription>
            {t('tasks.createDescription', { project: projectKey })}
          </DialogDescription>
        </DialogHeader>
        {open ? <TaskForm projectKey={projectKey} onDone={() => onOpenChange(false)} /> : null}
      </DialogContent>
    </Dialog>
  );
}

const isStatus = (value: string) => isOneOf(TASK_STATUSES, value);
const isPriority = (value: string) => isOneOf(TASK_PRIORITIES, value);
const isKind = (value: string) => isOneOf(TASK_KINDS, value);

function TaskForm({ projectKey, onDone }: { projectKey: string; onDone: () => void }) {
  const t = useT();
  const create = useCreateTask();
  const sheet = useTaskSheet();
  const people = useUsers({ kind: 'staff', active: true, limit: 200 });

  const schema = useMemo(
    () =>
      z.object({
        title: boundedText(1, 200, t('validation.titleLength')),
        description: z.string().max(50000, t('validation.descriptionLength')),
        status: z.custom<TaskStatus>((value) => typeof value === 'string' && isStatus(value)),
        priority: z.custom<TaskPriority>((value) => typeof value === 'string' && isPriority(value)),
        kind: z.custom<TaskKind>((value) => typeof value === 'string' && isKind(value)),
        assignee: z.string(),
        estimate: z
          .string()
          .refine(
            (value) => value === '' || (/^\d+$/.test(value) && Number(value) <= 600000),
            t('validation.estimate'),
          ),
        due: z
          .string()
          .refine(
            (value) => value === '' || /^\d{4}-\d{2}-\d{2}$/.test(value),
            t('validation.date'),
          ),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: {
      title: '',
      description: '',
      status: 'todo' as TaskStatus,
      priority: 'medium' as TaskPriority,
      kind: 'task' as TaskKind,
      assignee: '',
      estimate: '',
      due: '',
    },
  });
  const errors = form.formState.errors;

  const onSubmit = form.handleSubmit((values) => {
    const body: CreateTask = {
      project: projectKey,
      title: values.title,
      description: values.description.trim() === '' ? null : values.description,
      status: values.status,
      priority: values.priority,
      kind: values.kind,
      assignee_id: values.assignee === '' ? null : values.assignee,
      estimate_minutes: values.estimate === '' ? null : Number(values.estimate),
      due_date: values.due === '' ? null : values.due,
    };
    create.mutate(body, {
      onSuccess: (task) => {
        toast.success(t('tasks.created'));
        onDone();
        sheet.open(task.key);
      },
      onError: (error) =>
        toast.error(
          t(
            errorMessageKeyWith(
              error,
              body.assignee_id ? { validation: 'common.assigneeRefused' } : {},
            ),
          ),
        ),
    });
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="new-task-title">{t('common.title')}</Label>
        <Input
          id="new-task-title"
          autoComplete="off"
          aria-invalid={errors.title ? true : undefined}
          aria-describedby={errors.title ? 'new-task-title-error' : undefined}
          {...form.register('title')}
        />
        <FieldError id="new-task-title-error" message={errors.title?.message} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="new-task-description">{t('tasks.descriptionLabel')}</Label>
        <Textarea
          id="new-task-description"
          className="min-h-28"
          aria-describedby="new-task-description-hint"
          {...form.register('description')}
        />
        <p id="new-task-description-hint" className="text-xs text-muted-foreground">
          {t('tasks.descriptionHint')}
        </p>
        <FieldError id="new-task-description-error" message={errors.description?.message} />
      </div>
      <div className="grid gap-4 sm:grid-cols-2">
        <Controller
          control={form.control}
          name="status"
          render={({ field }) => (
            <div className="flex flex-col gap-2">
              <Label htmlFor="new-task-status">{t('common.status')}</Label>
              <Select
                value={field.value}
                onValueChange={(next) => {
                  if (isStatus(next)) {
                    field.onChange(next);
                  }
                }}
              >
                <SelectTrigger id="new-task-status" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {TASK_STATUSES.map((item) => (
                    <SelectItem key={item} value={item}>
                      {t(TASK_STATUS_LABEL_KEYS[item])}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}
        />
        <Controller
          control={form.control}
          name="priority"
          render={({ field }) => (
            <div className="flex flex-col gap-2">
              <Label htmlFor="new-task-priority">{t('tasks.priorityLabel')}</Label>
              <Select
                value={field.value}
                onValueChange={(next) => {
                  if (isPriority(next)) {
                    field.onChange(next);
                  }
                }}
              >
                <SelectTrigger id="new-task-priority" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {TASK_PRIORITIES.map((item) => (
                    <SelectItem key={item} value={item}>
                      {t(TASK_PRIORITY_LABEL_KEYS[item])}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}
        />
        <Controller
          control={form.control}
          name="kind"
          render={({ field }) => (
            <div className="flex flex-col gap-2">
              <Label htmlFor="new-task-kind">{t('common.type')}</Label>
              <Select
                value={field.value}
                onValueChange={(next) => {
                  if (isKind(next)) {
                    field.onChange(next);
                  }
                }}
              >
                <SelectTrigger id="new-task-kind" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {TASK_KINDS.map((item) => (
                    <SelectItem key={item} value={item}>
                      {t(TASK_KIND_LABEL_KEYS[item])}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}
        />
        <Controller
          control={form.control}
          name="assignee"
          render={({ field }) => (
            <div className="flex flex-col gap-2">
              <Label htmlFor="new-task-assignee">{t('tasks.assigneeLabel')}</Label>
              <Select
                value={field.value === '' ? 'none' : field.value}
                onValueChange={(next) => field.onChange(next === 'none' ? '' : next)}
              >
                <SelectTrigger id="new-task-assignee" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="none">{t('tasks.assigneeNone')}</SelectItem>
                  {(people.data?.items ?? []).map((user) => (
                    <SelectItem key={user.id} value={user.id}>
                      {user.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}
        />
        <div className="flex flex-col gap-2">
          <Label htmlFor="new-task-estimate">{t('tasks.estimateLabel')}</Label>
          <Input
            id="new-task-estimate"
            type="number"
            inputMode="numeric"
            min={0}
            max={600000}
            aria-invalid={errors.estimate ? true : undefined}
            aria-describedby={errors.estimate ? 'new-task-estimate-error' : undefined}
            {...form.register('estimate')}
          />
          <FieldError id="new-task-estimate-error" message={errors.estimate?.message} />
        </div>
        <div className="flex flex-col gap-2">
          <Label htmlFor="new-task-due">{t('tasks.dueDateLabel')}</Label>
          <Input
            id="new-task-due"
            type="date"
            aria-invalid={errors.due ? true : undefined}
            aria-describedby={errors.due ? 'new-task-due-error' : undefined}
            {...form.register('due')}
          />
          <FieldError id="new-task-due-error" message={errors.due?.message} />
        </div>
      </div>
      <DialogFooter>
        <Button type="submit" disabled={create.isPending}>
          {create.isPending ? t('common.saving') : t('tasks.createSubmit')}
        </Button>
      </DialogFooter>
    </form>
  );
}
