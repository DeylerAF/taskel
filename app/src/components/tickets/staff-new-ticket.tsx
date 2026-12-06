'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import Link from 'next/link';
import { useRouter } from 'next/navigation';
import { useMemo, type ClipboardEvent } from 'react';
import { Controller, useForm, useWatch } from 'react-hook-form';
import { toast } from 'sonner';
import { FieldError } from '@/components/common/field-error';
import { PageHeader } from '@/components/common/page-header';
import { AttachmentPicker } from '@/components/portal/attachment-picker';
import { PendingFileList } from '@/components/portal/pending-files';
import { Button } from '@/components/ui/button';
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
import { usePendingFiles } from '@/hooks/use-pending-files';
import { useProjects } from '@/hooks/use-projects';
import { useCreateStaffTicket, useUploadTicketFiles } from '@/hooks/use-tickets';
import { useUsers } from '@/hooks/use-users';
import { errorMessageKey } from '@/lib/api/errors';
import { checkFiles, describeRejections, filesFromClipboard } from '@/lib/attachments';
import { useT } from '@/lib/i18n/i18n-provider';
import { TICKET_KIND_LABEL_KEYS, TICKET_PRIORITY_LABEL_KEYS } from '@/lib/labels';
import { ticketFormSchema } from '@/lib/ticket-form';
import { TICKET_KINDS, TICKET_PRIORITIES, staffTicketHref } from '@/lib/tickets';
import { isOneOf } from '@/lib/validation';
import { z } from '@/lib/zod';
import type { CreateTicket } from '@/types/api';

/** The value of a select that means nothing: no reporter, no project. */
const NONE = 'none';

/**
 * `/tickets/new/`: a ticket made by staff for a client (docs/milestones/M3-tickets.md, App). The client comes first: its
 * people and its projects are the choices of the other two selects. The rules of the form are the portal's (`ticketFormSchema`),
 * plus the client. The ticket is created first, then each file is sent to it, as on the portal; a file the server refuses is
 * named in a message, and the ticket opens anyway.
 */
export function StaffNewTicket() {
  const t = useT();
  const router = useRouter();
  const clients = useClients({ active: true, limit: 200 });
  const create = useCreateStaffTicket();
  const upload = useUploadTicketFiles();
  const pending = usePendingFiles();
  const schema = useMemo(
    () =>
      z.intersection(
        ticketFormSchema(t),
        z.object({
          client: z.string().refine((value) => value !== '', t('tickets.clientRequired')),
          reporter: z.string(),
        }),
      ),
    [t],
  );

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: {
      client: '',
      reporter: NONE,
      kind: 'bug',
      title: '',
      description: '',
      project: NONE,
      priority: 'medium',
      steps: '',
      expected: '',
      actual: '',
      environment: '',
    },
  });
  const errors = form.formState.errors;
  const kind = useWatch({ control: form.control, name: 'kind' });
  const clientId = useWatch({ control: form.control, name: 'client' });
  // The people and the projects of a client are asked for once a client is chosen.
  const chosen = clientId !== '';
  const people = useUsers(
    { kind: 'client', client_id: clientId, active: true, limit: 200 },
    chosen,
  );
  const projects = useProjects({ client_id: clientId, archived: false, limit: 200 }, chosen);
  const busy = create.isPending || upload.isPending;

  function addFiles(incoming: File[]) {
    const { accepted, rejected } = checkFiles(incoming, pending.files.length);
    if (accepted.length > 0) {
      pending.add(accepted);
    }
    if (rejected.length > 0) {
      toast.error(t('portal.filesNotAdded', { list: describeRejections(rejected, t) }));
    }
  }

  function onPaste(event: ClipboardEvent<HTMLFormElement>) {
    const files = filesFromClipboard(event.clipboardData);
    if (files.length > 0) {
      event.preventDefault();
      addFiles(files);
    }
  }

  const onSubmit = form.handleSubmit((values) => {
    if (!isOneOf(TICKET_KINDS, values.kind) || !isOneOf(TICKET_PRIORITIES, values.priority)) {
      return;
    }
    const body: CreateTicket = {
      client_id: values.client,
      kind: values.kind,
      title: values.title,
      description: values.description,
      priority: values.priority,
    };
    if (values.reporter !== NONE) {
      body.reporter_id = values.reporter;
    }
    if (values.project !== NONE) {
      body.project = values.project;
    }
    if (values.kind === 'bug') {
      body.steps_to_reproduce = values.steps.trim();
      body.expected_behavior = values.expected.trim();
      body.actual_behavior = values.actual.trim();
      body.environment = values.environment.trim();
    }
    const files = pending.files.map((item) => item.file);
    create.mutate(body, {
      onSuccess: async (ticket) => {
        if (files.length > 0) {
          const refused = await upload.mutateAsync({ key: ticket.key, files });
          if (refused.length > 0) {
            toast.error(t('portal.filesNotAdded', { list: describeRejections(refused, t) }));
          }
        }
        toast.success(t('portal.ticketCreated'));
        router.push(staffTicketHref(ticket.key));
      },
      onError: (error) => toast.error(t(errorMessageKey(error))),
    });
  });

  return (
    <div className="mx-auto flex w-full max-w-3xl flex-col gap-6">
      <PageHeader title={t('tickets.newTitle')} description={t('tickets.newDescription')} />

      <form noValidate className="flex flex-col gap-6" onSubmit={onSubmit} onPaste={onPaste}>
        <div className="grid gap-4 sm:grid-cols-2">
          <div className="flex flex-col gap-2">
            <Label htmlFor="staff-ticket-client">{t('common.client')}</Label>
            <Controller
              control={form.control}
              name="client"
              render={({ field }) => (
                <Select
                  value={field.value}
                  disabled={busy}
                  onValueChange={(next) => {
                    field.onChange(next);
                    form.setValue('reporter', NONE);
                    form.setValue('project', NONE);
                  }}
                >
                  <SelectTrigger
                    id="staff-ticket-client"
                    className="w-full"
                    aria-invalid={errors.client ? true : undefined}
                  >
                    <SelectValue placeholder={t('tickets.chooseClient')} />
                  </SelectTrigger>
                  <SelectContent>
                    {(clients.data?.items ?? []).map((item) => (
                      <SelectItem key={item.id} value={item.id}>
                        {item.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            />
            <FieldError id="staff-ticket-client-error" message={errors.client?.message} />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="staff-ticket-reporter">{t('portal.reporter')}</Label>
            <Controller
              control={form.control}
              name="reporter"
              render={({ field }) => (
                <Select
                  value={field.value}
                  disabled={!chosen || busy}
                  onValueChange={field.onChange}
                >
                  <SelectTrigger id="staff-ticket-reporter" className="w-full">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value={NONE}>{t('tickets.noReporter')}</SelectItem>
                    {(people.data?.items ?? []).map((item) => (
                      <SelectItem key={item.id} value={item.id}>
                        {item.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            />
          </div>
        </div>

        <div className="grid gap-4 sm:grid-cols-2">
          <div className="flex flex-col gap-2">
            <Label htmlFor="ticket-kind">{t('common.type')}</Label>
            <Controller
              control={form.control}
              name="kind"
              render={({ field }) => (
                <Select value={field.value} disabled={busy} onValueChange={field.onChange}>
                  <SelectTrigger id="ticket-kind" className="w-full">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {TICKET_KINDS.map((item) => (
                      <SelectItem key={item} value={item}>
                        {t(TICKET_KIND_LABEL_KEYS[item])}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            />
          </div>
          <div className="flex flex-col gap-2">
            <Label htmlFor="ticket-priority">{t('tasks.priorityLabel')}</Label>
            <Controller
              control={form.control}
              name="priority"
              render={({ field }) => (
                <Select value={field.value} disabled={busy} onValueChange={field.onChange}>
                  <SelectTrigger id="ticket-priority" className="w-full">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {TICKET_PRIORITIES.map((item) => (
                      <SelectItem key={item} value={item}>
                        {t(TICKET_PRIORITY_LABEL_KEYS[item])}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}
            />
          </div>
        </div>

        <div className="flex flex-col gap-2">
          <Label htmlFor="ticket-project">{t('common.project')}</Label>
          <Controller
            control={form.control}
            name="project"
            render={({ field }) => (
              <Select value={field.value} disabled={!chosen || busy} onValueChange={field.onChange}>
                <SelectTrigger id="ticket-project" className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={NONE}>{t('portal.noProject')}</SelectItem>
                  {(projects.data?.items ?? []).map((item) => (
                    <SelectItem key={item.key} value={item.key}>
                      {item.key} · {item.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          />
        </div>

        <div className="flex flex-col gap-2">
          <Label htmlFor="ticket-title">{t('common.title')}</Label>
          <Input
            id="ticket-title"
            autoComplete="off"
            aria-invalid={errors.title ? true : undefined}
            aria-describedby={errors.title ? 'ticket-title-error' : 'ticket-title-hint'}
            {...form.register('title')}
          />
          {errors.title ? (
            <FieldError id="ticket-title-error" message={errors.title.message} />
          ) : (
            <p id="ticket-title-hint" className="text-xs text-muted-foreground">
              {t('portal.titleHint')}
            </p>
          )}
        </div>

        <div className="flex flex-col gap-2">
          <Label htmlFor="ticket-description">{t('common.description')}</Label>
          <Textarea
            id="ticket-description"
            className="min-h-40"
            aria-invalid={errors.description ? true : undefined}
            aria-describedby={
              errors.description ? 'ticket-description-error' : 'ticket-description-hint'
            }
            {...form.register('description')}
          />
          {errors.description ? (
            <FieldError id="ticket-description-error" message={errors.description.message} />
          ) : (
            <p id="ticket-description-hint" className="text-xs text-muted-foreground">
              {t('tasks.descriptionHint')}
            </p>
          )}
        </div>

        {kind === 'bug' ? (
          <div className="flex flex-col gap-4 rounded-lg border border-border p-4">
            <p className="text-sm text-muted-foreground">{t('portal.bugHint')}</p>
            <div className="flex flex-col gap-2">
              <Label htmlFor="ticket-steps">{t('portal.stepsLabel')}</Label>
              <Textarea
                id="ticket-steps"
                className="min-h-24"
                aria-invalid={errors.steps ? true : undefined}
                aria-describedby={errors.steps ? 'ticket-steps-error' : undefined}
                {...form.register('steps')}
              />
              <FieldError id="ticket-steps-error" message={errors.steps?.message} />
            </div>
            <div className="flex flex-col gap-2">
              <Label htmlFor="ticket-expected">{t('portal.expectedLabel')}</Label>
              <Textarea
                id="ticket-expected"
                className="min-h-20"
                aria-invalid={errors.expected ? true : undefined}
                aria-describedby={errors.expected ? 'ticket-expected-error' : undefined}
                {...form.register('expected')}
              />
              <FieldError id="ticket-expected-error" message={errors.expected?.message} />
            </div>
            <div className="flex flex-col gap-2">
              <Label htmlFor="ticket-actual">{t('portal.actualLabel')}</Label>
              <Textarea
                id="ticket-actual"
                className="min-h-20"
                aria-invalid={errors.actual ? true : undefined}
                aria-describedby={errors.actual ? 'ticket-actual-error' : undefined}
                {...form.register('actual')}
              />
              <FieldError id="ticket-actual-error" message={errors.actual?.message} />
            </div>
            <div className="flex flex-col gap-2">
              <Label htmlFor="ticket-environment">{t('portal.environmentLabel')}</Label>
              <Input
                id="ticket-environment"
                autoComplete="off"
                aria-invalid={errors.environment ? true : undefined}
                aria-describedby={
                  errors.environment ? 'ticket-environment-error' : 'ticket-environment-hint'
                }
                {...form.register('environment')}
              />
              {errors.environment ? (
                <FieldError id="ticket-environment-error" message={errors.environment.message} />
              ) : (
                <p id="ticket-environment-hint" className="text-xs text-muted-foreground">
                  {t('portal.environmentHint')}
                </p>
              )}
            </div>
          </div>
        ) : null}

        <section aria-labelledby="ticket-files-title" className="flex flex-col gap-3">
          <h2 id="ticket-files-title" className="text-sm font-medium">
            {t('portal.filesLabel')}
          </h2>
          <p className="text-xs text-muted-foreground">{t('portal.filesHint')}</p>
          <AttachmentPicker id="staff-ticket-files" disabled={busy} onFiles={addFiles} />
          <PendingFileList files={pending.files} onRemove={pending.remove} />
        </section>

        <div className="flex flex-wrap justify-end gap-2">
          <Button asChild variant="outline">
            <Link href="/tickets/">{t('common.cancel')}</Link>
          </Button>
          <Button type="submit" disabled={busy}>
            {busy ? t('common.saving') : t('tickets.submitNew')}
          </Button>
        </div>
      </form>
    </div>
  );
}
