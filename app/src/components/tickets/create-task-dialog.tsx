'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useMemo } from 'react';
import { Controller, useForm } from 'react-hook-form';
import { toast } from 'sonner';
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
import { useProjects } from '@/hooks/use-projects';
import { useCreateTicketTask } from '@/hooks/use-tickets';
import { errorMessageKey } from '@/lib/api/errors';
import { type Translate, useT } from '@/lib/i18n/i18n-provider';
import { charCount } from '@/lib/validation';
import { z } from '@/lib/zod';
import type { CreateTicketTask } from '@/types/api';

/** The limits of the server for a task's text (docs/milestones/M2-work-and-mcp.md) and the title the form shows. */
const TITLE_LIMIT = 200;
const DESCRIPTION_LIMIT = 50000;

interface CreateTaskDialogProps {
  ticketKey: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/**
 * Makes a task from a ticket (`POST /tickets/{key}/tasks`). The task is linked to the ticket and has its own title, which is
 * required: the ticket's title is the client's text, so the server never copies it into a task (milestone M3, security review).
 * The project is any active project, because the work may belong to the company rather than to the client. The form starts
 * empty every time it opens.
 */
export function CreateTaskDialog({ ticketKey, open, onOpenChange }: CreateTaskDialogProps) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('tickets.createTaskTitle')}</DialogTitle>
          <DialogDescription>
            {t('tickets.createTaskDescription', { key: ticketKey })}
          </DialogDescription>
        </DialogHeader>
        {open ? (
          <TaskFromTicketForm ticketKey={ticketKey} onDone={() => onOpenChange(false)} />
        ) : null}
      </DialogContent>
    </Dialog>
  );
}

function buildSchema(t: Translate) {
  return z.object({
    project: z.string().refine((value) => value !== '', t('tickets.projectRequired')),
    title: z
      .string()
      .refine((value) => value.trim() !== '', t('tickets.taskTitleRequired'))
      .refine((value) => charCount(value.trim()) <= TITLE_LIMIT, t('validation.titleLength')),
    description: z
      .string()
      .refine((value) => charCount(value) <= DESCRIPTION_LIMIT, t('validation.descriptionLength')),
  });
}

function TaskFromTicketForm({ ticketKey, onDone }: { ticketKey: string; onDone: () => void }) {
  const t = useT();
  const create = useCreateTicketTask();
  const projects = useProjects({ archived: false, limit: 200 });
  const schema = useMemo(() => buildSchema(t), [t]);

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: { project: '', title: '', description: '' },
  });
  const errors = form.formState.errors;

  const onSubmit = form.handleSubmit((values) => {
    const title = values.title.trim();
    const description = values.description.trim();
    const body: CreateTicketTask = {
      project: values.project,
      title,
      description: description === '' ? null : values.description,
    };
    create.mutate(
      { key: ticketKey, body },
      {
        onSuccess: () => {
          toast.success(t('tickets.taskCreated'));
          onDone();
        },
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      <div className="flex flex-col gap-2">
        <Label htmlFor="task-from-ticket-project">{t('tickets.taskProject')}</Label>
        <Controller
          control={form.control}
          name="project"
          render={({ field }) => (
            <Select value={field.value} onValueChange={field.onChange}>
              <SelectTrigger
                id="task-from-ticket-project"
                className="w-full"
                aria-invalid={errors.project ? true : undefined}
              >
                <SelectValue placeholder={t('tickets.chooseProject')} />
              </SelectTrigger>
              <SelectContent>
                {(projects.data?.items ?? []).map((item) => (
                  <SelectItem key={item.key} value={item.key}>
                    {item.key} · {item.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        />
        <FieldError id="task-from-ticket-project-error" message={errors.project?.message} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="task-from-ticket-title">{t('tickets.taskTitle')}</Label>
        <Input
          id="task-from-ticket-title"
          autoComplete="off"
          aria-invalid={errors.title ? true : undefined}
          aria-describedby="task-from-ticket-title-hint"
          {...form.register('title')}
        />
        <p id="task-from-ticket-title-hint" className="text-xs text-muted-foreground">
          {t('tickets.taskTitleHint')}
        </p>
        <FieldError id="task-from-ticket-title-error" message={errors.title?.message} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="task-from-ticket-description">{t('tasks.descriptionLabel')}</Label>
        <Textarea
          id="task-from-ticket-description"
          className="min-h-28"
          aria-invalid={errors.description ? true : undefined}
          {...form.register('description')}
        />
        <FieldError id="task-from-ticket-description-error" message={errors.description?.message} />
      </div>
      <DialogFooter>
        <Button type="submit" disabled={create.isPending}>
          {create.isPending ? t('common.saving') : t('tickets.taskSubmit')}
        </Button>
      </DialogFooter>
    </form>
  );
}
