'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { useRouter } from 'next/navigation';
import { useMemo } from 'react';
import { Controller, useForm } from 'react-hook-form';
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';
import { useClients } from '@/hooks/use-clients';
import { useUsers } from '@/hooks/use-users';
import { useCreateProject, useUpdateProject } from '@/hooks/use-projects';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { boundedText } from '@/lib/validation';
import type { CreateProject, ProjectDto, UpdateProject } from '@/types/api';

/** The internal project's value in the client select (a project without a client). */
const INTERNAL = 'internal';

/** The value of a project with nobody in charge in the person select. */
const NOBODY = 'nobody';

/** What a refused save says when it names a person: the other fields are checked before they are sent. */
const LEAD_REFUSED = { validation: 'common.assigneeRefused' } as const;

interface ProjectDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The project to edit, or null to create one. */
  project: ProjectDto | null;
}

/** Creates a project, or edits one. The key is set once, when the project is created. */
export function ProjectDialog({ open, onOpenChange, project }: ProjectDialogProps) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{project ? t('projects.editTitle') : t('projects.createTitle')}</DialogTitle>
          <DialogDescription>
            {project ? t('projects.editDescription') : t('projects.createDescription')}
          </DialogDescription>
        </DialogHeader>
        {open ? <ProjectForm project={project} onDone={() => onOpenChange(false)} /> : null}
      </DialogContent>
    </Dialog>
  );
}

const KEY_PATTERN = /^[A-Z][A-Z0-9]{1,9}$/;

function ProjectForm({ project, onDone }: { project: ProjectDto | null; onDone: () => void }) {
  const t = useT();
  const router = useRouter();
  const create = useCreateProject();
  const update = useUpdateProject();
  const clients = useClients({ limit: 200 });
  // People only: an agent hands its tickets to the person in charge, so it cannot be one (docs/agents.md).
  const people = useUsers({ kind: 'staff', active: true, agent: false, limit: 200 });
  const choices = people.data?.items ?? [];
  const leadListed = choices.some((person) => person.id === project?.lead_id);

  const schema = useMemo(
    () =>
      z.object({
        key: z
          .string()
          .refine(
            (value) => KEY_PATTERN.test(value.trim().toUpperCase()),
            t('projects.keyInvalid'),
          ),
        name: boundedText(1, 120, t('validation.nameLength')),
        description: z.string(),
        client: z.string(),
        lead: z.string(),
        archived: z.boolean(),
      }),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: {
      key: project?.key ?? '',
      name: project?.name ?? '',
      description: project?.description ?? '',
      client: project?.client_id ?? INTERNAL,
      lead: project?.lead_id ?? NOBODY,
      archived: project?.is_archived ?? false,
    },
  });
  const errors = form.formState.errors;
  const pending = create.isPending || update.isPending;

  const onSubmit = form.handleSubmit((values) => {
    const clientId = values.client === INTERNAL ? null : values.client;
    const leadId = values.lead === NOBODY ? null : values.lead;
    if (project === null) {
      const body: CreateProject = {
        key: values.key.trim().toUpperCase(),
        name: values.name,
        description: values.description,
        client_id: clientId,
        lead_id: leadId,
      };
      create.mutate(body, {
        onSuccess: (created) => {
          toast.success(t('projects.created'));
          onDone();
          router.push(`/projects/view/?key=${encodeURIComponent(created.key)}`);
        },
        onError: (error) =>
          toast.error(
            t(
              errorMessageKeyWith(error, {
                conflict: 'projects.keyTaken',
                ...(leadId === null ? {} : LEAD_REFUSED),
              }),
            ),
          ),
      });
      return;
    }
    // Only the fields that changed are sent.
    const body: UpdateProject = {};
    if (values.name !== project.name) {
      body.name = values.name;
    }
    if (values.description !== project.description) {
      body.description = values.description;
    }
    if (clientId !== project.client_id) {
      body.client_id = clientId;
    }
    if (leadId !== project.lead_id) {
      body.lead_id = leadId;
    }
    if (values.archived !== project.is_archived) {
      body.is_archived = values.archived;
    }
    if (Object.keys(body).length === 0) {
      onDone();
      return;
    }
    update.mutate(
      { key: project.key, body },
      {
        onSuccess: () => {
          toast.success(t('projects.saved'));
          onDone();
        },
        onError: (error) =>
          toast.error(t(errorMessageKeyWith(error, body.lead_id ? LEAD_REFUSED : {}))),
      },
    );
  });

  return (
    <form noValidate className="flex flex-col gap-4" onSubmit={onSubmit}>
      {project === null ? (
        <div className="flex flex-col gap-2">
          <Label htmlFor="project-key">{t('projects.keyLabel')}</Label>
          <Input
            id="project-key"
            autoComplete="off"
            className="font-mono uppercase"
            aria-invalid={errors.key ? true : undefined}
            aria-describedby={errors.key ? 'project-key-error' : 'project-key-hint'}
            {...form.register('key')}
          />
          {errors.key ? (
            <FieldError id="project-key-error" message={errors.key.message} />
          ) : (
            <p id="project-key-hint" className="text-xs text-muted-foreground">
              {t('projects.keyHint')}
            </p>
          )}
        </div>
      ) : (
        <p className="text-sm text-muted-foreground">
          {t('projects.keyLabel')}: <span className="font-mono text-foreground">{project.key}</span>
        </p>
      )}
      <div className="flex flex-col gap-2">
        <Label htmlFor="project-name">{t('common.name')}</Label>
        <Input
          id="project-name"
          autoComplete="off"
          aria-invalid={errors.name ? true : undefined}
          aria-describedby={errors.name ? 'project-name-error' : undefined}
          {...form.register('name')}
        />
        <FieldError id="project-name-error" message={errors.name?.message} />
      </div>
      <div className="flex flex-col gap-2">
        <Label htmlFor="project-description">{t('common.description')}</Label>
        <Textarea
          id="project-description"
          className="min-h-24"
          aria-describedby="project-description-hint"
          {...form.register('description')}
        />
        <p id="project-description-hint" className="text-xs text-muted-foreground">
          {t('tasks.descriptionHint')}
        </p>
      </div>
      <Controller
        control={form.control}
        name="client"
        render={({ field }) => (
          <div className="flex flex-col gap-2">
            <Label htmlFor="project-client">{t('common.client')}</Label>
            <Select value={field.value} onValueChange={field.onChange}>
              <SelectTrigger id="project-client" className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={INTERNAL}>{t('projects.internal')}</SelectItem>
                {(clients.data?.items ?? []).map((client) => (
                  <SelectItem key={client.id} value={client.id}>
                    {client.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        )}
      />
      <Controller
        control={form.control}
        name="lead"
        render={({ field }) => (
          <div className="flex flex-col gap-2">
            <Label htmlFor="project-lead">{t('projects.lead')}</Label>
            <Select value={field.value} onValueChange={field.onChange}>
              <SelectTrigger
                id="project-lead"
                className="w-full"
                aria-describedby="project-lead-hint"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={NOBODY}>{t('projects.leadNone')}</SelectItem>
                {project?.lead_id && !leadListed ? (
                  <SelectItem value={project.lead_id}>{project.lead_name}</SelectItem>
                ) : null}
                {choices.map((person) => (
                  <SelectItem key={person.id} value={person.id}>
                    {person.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <p id="project-lead-hint" className="text-xs text-muted-foreground">
              {t('projects.leadHint')}
            </p>
          </div>
        )}
      />
      {project === null ? null : (
        <Controller
          control={form.control}
          name="archived"
          render={({ field }) => (
            <SwitchField
              id="project-archived"
              label={t('projects.archivedLabel')}
              hint={t('projects.archivedHint')}
              checked={field.value}
              onCheckedChange={field.onChange}
            />
          )}
        />
      )}
      <DialogFooter>
        <Button type="submit" disabled={pending}>
          {pending ? t('common.saving') : t('common.save')}
        </Button>
      </DialogFooter>
    </form>
  );
}
