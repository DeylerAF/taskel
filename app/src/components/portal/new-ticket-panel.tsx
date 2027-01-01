'use client';

import { zodResolver } from '@hookform/resolvers/zod';
import { MessageSquare } from 'lucide-react';
import Link from 'next/link';
import { useRouter } from 'next/navigation';
import { useMemo, useState, type ClipboardEvent } from 'react';
import { Controller, useForm, useWatch } from 'react-hook-form';
import { toast } from 'sonner';
import { FieldError } from '@/components/common/field-error';
import { PageHeader } from '@/components/common/page-header';
import { AssistantPanel } from '@/components/portal/assistant/assistant-panel';
import { AttachmentPicker } from '@/components/portal/attachment-picker';
import { PendingFileList } from '@/components/portal/pending-files';
import { SimilarTickets } from '@/components/portal/similar-tickets';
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
import {
  FORM_NO_PROJECT,
  TICKET_FORM_DEFAULTS,
  type FormField,
  type TicketFormValues,
} from '@/lib/assistant/form';
import { isShareSpent, useAssistantStatus } from '@/hooks/use-assistant';
import { ticketFormBridge, useAssistantChat } from '@/hooks/use-assistant-chat';
import { useDebouncedValue } from '@/hooks/use-debounced-value';
import { useDocumentTitle } from '@/hooks/use-document-title';
import { usePendingFiles } from '@/hooks/use-pending-files';
import { usePortalProjects } from '@/hooks/use-portal';
import { useCreateTicket, useUploadTicketFiles } from '@/hooks/use-tickets';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey } from '@/lib/api/errors';
import { checkFiles, describeRejections, filesFromClipboard } from '@/lib/attachments';
import { useT } from '@/lib/i18n/i18n-provider';
import { TICKET_KIND_LABEL_KEYS, TICKET_PRIORITY_LABEL_KEYS } from '@/lib/labels';
import { ticketFormSchema } from '@/lib/ticket-form';
import { TICKET_KINDS, TICKET_PRIORITIES, ticketHref } from '@/lib/tickets';
import { cn } from '@/lib/utils';
import { isOneOf } from '@/lib/validation';
import type { CreateTicket } from '@/types/api';

/**
 * The mark of a field the assistant has just written: a ring around its block, shown for a moment. The block gets room of 8 px
 * inside the ring for its label, and the negative margin gives that room back, so the marked field does not move (milestone M5-0A,
 * item 12).
 */
const CHANGED_MARK =
  'rounded-md p-2 -m-2 ring-2 ring-primary/40 ring-offset-1 ring-offset-background transition-shadow';

/**
 * `/portal/tickets/new/`: the form of a new ticket (docs/milestones/M3-tickets.md, App). It works without any assistant: the
 * ticket is created first, then each file is sent to it. A file that the server refuses is named in a message, and the ticket
 * opens anyway, because it exists. When the assistant is available to the caller, its chat stands beside the form (above it on
 * a narrow screen, behind a switch), and the form keeps every rule and the one button that makes the ticket
 * (docs/milestones/M6-assistant.md, App).
 */
export function NewTicketPanel() {
  const t = useT();
  useDocumentTitle(t('portal.newTicket'));
  const router = useRouter();
  const projects = usePortalProjects();
  const create = useCreateTicket();
  const upload = useUploadTicketFiles();
  const pending = usePendingFiles();
  const schema = useMemo(() => ticketFormSchema(t), [t]);
  const status = useAssistantStatus();
  const provider = status.data?.available === true ? status.data.provider : null;
  // A spent daily share keeps the chat on the page, with its own sentence, until a status says the assistant is available again.
  const shareSpent = isShareSpent(status.data);
  const [chatOpen, setChatOpen] = useState(false);

  const form = useForm({
    resolver: zodResolver(schema),
    defaultValues: TICKET_FORM_DEFAULTS,
  });
  const errors = form.formState.errors;
  const watched = useWatch({ control: form.control });
  const current = { ...TICKET_FORM_DEFAULTS, ...watched } as TicketFormValues;
  const kind = current.kind;
  // The similar tickets are asked for the title as it stands a moment after the last key, not on every key.
  const similarTitle = useDebouncedValue(current.title.trim(), 400);
  const busy = create.isPending || upload.isPending;

  const bridge = useMemo(() => ticketFormBridge(form), [form]);
  const { chat, state: chatState } = useAssistantChat({
    enabled: provider !== null || shareSpent,
    form: bridge,
    messageMaxChars: status.data?.message_max_chars,
    available: provider !== null,
    shareSpent,
  });

  function markOf(field: FormField): string | undefined {
    return chatState.changed.includes(field) ? CHANGED_MARK : undefined;
  }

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
      kind: values.kind,
      title: values.title,
      description: values.description,
      priority: values.priority,
    };
    if (values.project !== FORM_NO_PROJECT) {
      body.project = values.project;
    }
    if (values.kind === 'bug') {
      body.steps_to_reproduce = values.steps.trim();
      body.expected_behavior = values.expected.trim();
      body.actual_behavior = values.actual.trim();
      body.environment = values.environment.trim();
    }
    // The ticket names the conversation only when the assistant wrote in it. The fields above stay the ones that are sent.
    const assistantSession = chat?.ticketSessionId() ?? null;
    if (assistantSession !== null) {
      body.assistant_session_id = assistantSession;
    }
    const files = pending.files.map((item) => item.file);
    const send = (sent: CreateTicket): void => {
      create.mutate(sent, {
        onSuccess: async (ticket) => {
          chat?.reset();
          if (files.length > 0) {
            const refused = await upload.mutateAsync({ key: ticket.key, files });
            if (refused.length > 0) {
              toast.error(t('portal.filesNotAdded', { list: describeRejections(refused, t) }));
            }
          }
          toast.success(t('portal.ticketCreated'));
          router.push(ticketHref(ticket.key));
        },
        onError: (error) => {
          // A conversation that closed, or made a ticket, meanwhile cannot be named. The form still makes the ticket, without it.
          if (
            sent.assistant_session_id &&
            error instanceof ApiError &&
            (error.code === 'conflict' || error.code === 'not_found')
          ) {
            send({ ...sent, assistant_session_id: null });
            return;
          }
          toast.error(t(errorMessageKey(error)));
        },
      });
    };
    send(body);
  });

  const formElement = (
    <form noValidate className="flex min-w-0 flex-col gap-6" onSubmit={onSubmit} onPaste={onPaste}>
      <div className="grid gap-4 sm:grid-cols-2 sm:gap-x-6">
        <div className={cn('flex flex-col gap-2', markOf('kind'))}>
          <Label htmlFor="ticket-kind">{t('common.type')}</Label>
          <Controller
            control={form.control}
            name="kind"
            render={({ field }) => (
              <Select value={field.value} onValueChange={field.onChange}>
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
        <div className={cn('flex flex-col gap-2', markOf('priority'))}>
          <Label htmlFor="ticket-priority">{t('tasks.priorityLabel')}</Label>
          <Controller
            control={form.control}
            name="priority"
            render={({ field }) => (
              <Select value={field.value} onValueChange={field.onChange}>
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

      <div className={cn('flex flex-col gap-2', markOf('project'))}>
        <Label htmlFor="ticket-project">{t('common.project')}</Label>
        <Controller
          control={form.control}
          name="project"
          render={({ field }) => (
            <Select value={field.value} onValueChange={field.onChange}>
              <SelectTrigger id="ticket-project" className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value={FORM_NO_PROJECT}>{t('portal.noProject')}</SelectItem>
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

      <div className={cn('flex flex-col gap-2', markOf('title'))}>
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
        <SimilarTickets title={similarTitle} />
      </div>

      <div className={cn('flex flex-col gap-2', markOf('description'))}>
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
        <div className="flex flex-col gap-6 rounded-lg border border-border p-4">
          <p className="text-sm text-muted-foreground">{t('portal.bugHint')}</p>
          <div className={cn('flex flex-col gap-2', markOf('steps'))}>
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
          <div className={cn('flex flex-col gap-2', markOf('expected'))}>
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
          <div className={cn('flex flex-col gap-2', markOf('actual'))}>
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
          <div className={cn('flex flex-col gap-2', markOf('environment'))}>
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
        <AttachmentPicker id="ticket-files" disabled={busy} onFiles={addFiles} />
        <PendingFileList files={pending.files} onRemove={pending.remove} />
      </section>

      <div className="flex flex-wrap justify-end gap-2">
        <Button asChild variant="outline">
          <Link href="/portal/tickets/">{t('common.cancel')}</Link>
        </Button>
        <Button type="submit" disabled={busy}>
          {busy ? t('portal.sending') : t('portal.submit')}
        </Button>
      </div>
    </form>
  );

  const chatShown = chat !== null;
  return (
    <div
      className={cn('mx-auto flex w-full flex-col gap-6', chatShown ? 'max-w-6xl' : 'max-w-3xl')}
    >
      <PageHeader title={t('portal.newTicket')} description={t('portal.newDescription')} />

      {chatShown ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="w-fit lg:hidden"
          aria-expanded={chatOpen}
          aria-controls="assistant-panel"
          onClick={() => setChatOpen((open) => !open)}
        >
          <MessageSquare aria-hidden="true" />
          {chatOpen ? t('assistant.close') : t('assistant.open')}
        </Button>
      ) : null}

      <div
        className={
          chatShown
            ? 'grid gap-6 lg:grid-cols-[minmax(0,1fr)_minmax(18rem,22rem)] lg:items-start'
            : undefined
        }
      >
        {chat !== null ? (
          <AssistantPanel
            id="assistant-panel"
            className={cn(chatOpen ? 'flex' : 'hidden', 'lg:flex lg:order-last lg:sticky lg:top-6')}
            chat={chat}
            state={chatState}
            values={current}
            // An open conversation keeps the model it opened with: its notice is the session's, the settings' only before one exists.
            provider={chatState.notice?.provider ?? provider}
            trainsOnContent={
              chatState.notice?.trainsOnContent ?? status.data?.trains_on_content ?? false
            }
          />
        ) : null}
        {formElement}
      </div>
    </div>
  );
}
