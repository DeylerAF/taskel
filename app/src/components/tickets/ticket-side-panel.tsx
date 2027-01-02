'use client';

import Link from 'next/link';
import { Plus } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { toast } from 'sonner';
import { ViaBadge } from '@/components/activity/via-badge';
import { clientDetailHref } from '@/components/clients/client-table';
import { AttachmentList } from '@/components/portal/attachment-list';
import { AttachmentPicker } from '@/components/portal/attachment-picker';
import { CreateTaskDialog } from '@/components/tickets/create-task-dialog';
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
import { useActivity } from '@/hooks/use-activity';
import { useProjects } from '@/hooks/use-projects';
import { useUpdateStaffTicket, useUploadTicketFiles } from '@/hooks/use-tickets';
import { useUsers } from '@/hooks/use-users';
import { useTaskSheet } from '@/hooks/use-task-sheet';
import { errorMessageKey, errorMessageKeyWith } from '@/lib/api/errors';
import { checkFiles, describeRejections } from '@/lib/attachments';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { formatDateTime, formatDuration } from '@/lib/format';
import { type MessageKey, type Translate, useI18n, useT } from '@/lib/i18n/i18n-provider';
import {
  ACTIVITY_ACTION_LABEL_KEYS,
  STAFF_TICKET_STATUS_LABEL_KEYS,
  TASK_STATUS_LABEL_KEYS,
  TICKET_KIND_LABEL_KEYS,
  TICKET_PRIORITY_LABEL_KEYS,
} from '@/lib/labels';
import { TICKET_KINDS, TICKET_PRIORITIES, TICKET_STATUSES } from '@/lib/tickets';
import { isOneOf } from '@/lib/validation';
import type { TicketDetailDto, UpdateTicket } from '@/types/api';

/** The value of a select that means nothing: no project, no assignee. */
const NONE = 'none';

/**
 * The side panel of a ticket: its fields (the four that staff change at once, and the client, the reporter and the dates),
 * the tasks linked to it with the minutes logged, its files and its activity. Every field saves when it changes.
 */
export function TicketSidePanel({ ticket }: { ticket: TicketDetailDto }) {
  const t = useT();

  return (
    <aside aria-label={t('tickets.details')} className="flex min-w-0 flex-col gap-6 text-sm">
      <TicketFields ticket={ticket} />
      <LinkedTasks ticket={ticket} />
      <TicketFiles ticket={ticket} />
      <TicketActivity ticket={ticket} />
    </aside>
  );
}

function FieldBox({ id, label, children }: { id: string; label: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <Label htmlFor={id}>{label}</Label>
      {children}
    </div>
  );
}

/** The fields of the ticket: the selects that save at once, then the facts that do not change here. */
function TicketFields({ ticket }: { ticket: TicketDetailDto }) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const update = useUpdateStaffTicket();
  const projects = useProjects({ client_id: ticket.client_id, archived: false, limit: 200 });
  const people = useUsers({ kind: 'staff', active: true, limit: 200 });
  const can = useCan();
  const busy = update.isPending || !can('tickets_work');

  function change(body: UpdateTicket) {
    update.mutate(
      { key: ticket.key, body },
      {
        onSuccess: () => toast.success(t('tickets.saved')),
        onError: (error) =>
          toast.error(
            t(
              'assignee_id' in body
                ? errorMessageKeyWith(error, { validation: 'common.assigneeRefused' })
                : errorMessageKey(error),
            ),
          ),
      },
    );
  }

  // A project or a person that is no longer among the choices (archived, or inactive) stays selectable, so the field shows it.
  const projectChoices = projects.data?.items ?? [];
  const projectListed =
    ticket.project_key === null || projectChoices.some((item) => item.key === ticket.project_key);
  const personChoices = people.data?.items ?? [];
  const personListed =
    ticket.assignee_id === null || personChoices.some((item) => item.id === ticket.assignee_id);
  const when = (value: string | null) =>
    value ? formatDateTime(value, locale, viewer.timezone) : t('tickets.notYet');

  return (
    <section aria-labelledby="ticket-fields-title" className="flex flex-col gap-4">
      <h2 id="ticket-fields-title" className="sr-only">
        {t('tickets.details')}
      </h2>
      <FieldBox id="ticket-status" label={t('common.status')}>
        <Select
          value={ticket.status}
          disabled={busy}
          onValueChange={(next) => {
            if (isOneOf(TICKET_STATUSES, next)) {
              change({ status: next });
            }
          }}
        >
          <SelectTrigger id="ticket-status" className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {TICKET_STATUSES.map((item) => (
              <SelectItem key={item} value={item}>
                {t(STAFF_TICKET_STATUS_LABEL_KEYS[item])}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </FieldBox>
      <FieldBox id="ticket-priority" label={t('tasks.priorityLabel')}>
        <Select
          value={ticket.priority}
          disabled={busy}
          onValueChange={(next) => {
            if (isOneOf(TICKET_PRIORITIES, next)) {
              change({ priority: next });
            }
          }}
        >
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
      </FieldBox>
      <FieldBox id="ticket-kind" label={t('common.type')}>
        <Select
          value={ticket.kind}
          disabled={busy}
          onValueChange={(next) => {
            if (isOneOf(TICKET_KINDS, next)) {
              change({ kind: next });
            }
          }}
        >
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
      </FieldBox>
      <FieldBox id="ticket-project" label={t('common.project')}>
        <Select
          value={ticket.project_key ?? NONE}
          disabled={busy}
          onValueChange={(next) => change({ project: next === NONE ? null : next })}
        >
          <SelectTrigger id="ticket-project" className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={NONE}>{t('portal.noProject')}</SelectItem>
            {projectListed || ticket.project_key === null ? null : (
              <SelectItem value={ticket.project_key}>
                {ticket.project_key} · {ticket.project_name}
              </SelectItem>
            )}
            {projectChoices.map((item) => (
              <SelectItem key={item.key} value={item.key}>
                {item.key} · {item.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </FieldBox>
      <FieldBox id="ticket-assignee" label={t('tickets.assignee')}>
        <Select
          value={ticket.assignee_id ?? NONE}
          disabled={busy}
          onValueChange={(next) => change({ assignee_id: next === NONE ? null : next })}
        >
          <SelectTrigger id="ticket-assignee" className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={NONE}>{t('tasks.assigneeNone')}</SelectItem>
            {personListed || ticket.assignee_id === null ? null : (
              <SelectItem value={ticket.assignee_id}>{ticket.assignee_name}</SelectItem>
            )}
            {personChoices.map((item) => (
              <SelectItem key={item.id} value={item.id}>
                {item.agent ? `${item.name} · ${t('agents.badge')}` : item.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </FieldBox>

      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2">
        <dt className="text-muted-foreground">{t('common.client')}</dt>
        <dd className="min-w-0 break-words">
          <Link
            href={clientDetailHref(ticket.client_id)}
            className="font-medium underline-offset-4 hover:underline"
          >
            {ticket.client_name}
          </Link>
        </dd>
        <dt className="text-muted-foreground">{t('portal.reporter')}</dt>
        <dd className="min-w-0 break-words">{ticket.reporter_name ?? t('tickets.noReporter')}</dd>
        <dt className="text-muted-foreground">{t('common.created')}</dt>
        <dd>{formatDateTime(ticket.created_at, locale, viewer.timezone)}</dd>
        <dt className="text-muted-foreground">{t('portal.updated')}</dt>
        <dd>{formatDateTime(ticket.updated_at, locale, viewer.timezone)}</dd>
        <dt className="text-muted-foreground">{t('tickets.firstResponse')}</dt>
        <dd>{when(ticket.first_response_at)}</dd>
        <dt className="text-muted-foreground">{t('tickets.resolvedAt')}</dt>
        <dd>{when(ticket.resolved_at)}</dd>
        <dt className="text-muted-foreground">{t('tickets.closedAt')}</dt>
        <dd>{when(ticket.closed_at)}</dd>
      </dl>
    </section>
  );
}

/** The tasks linked to the ticket, the minutes logged on them, and the button that makes a new one. */
function LinkedTasks({ ticket }: { ticket: TicketDetailDto }) {
  const t = useT();
  const sheet = useTaskSheet();
  const can = useCan();
  const [creating, setCreating] = useState(false);

  return (
    <section aria-labelledby="ticket-tasks-title" className="flex flex-col gap-3">
      <div className="flex items-center justify-between gap-2">
        <h2 id="ticket-tasks-title" className="text-sm font-semibold">
          {t('tickets.linkedTasks')}
        </h2>
        {can('tasks_work') ? (
          <Button type="button" variant="outline" size="sm" onClick={() => setCreating(true)}>
            <Plus />
            {t('tickets.createTask')}
          </Button>
        ) : null}
      </div>
      {ticket.linked_tasks.length === 0 ? (
        <p className="text-muted-foreground">{t('tickets.noLinkedTasks')}</p>
      ) : (
        <ul className="flex flex-col gap-2">
          {ticket.linked_tasks.map((task) => (
            <li key={task.id} className="flex flex-col gap-1 rounded-md border border-border p-3">
              <div className="flex flex-wrap items-center gap-2">
                <Link
                  href={sheet.hrefFor(task.key)}
                  className="font-mono text-xs font-medium underline-offset-4 hover:underline"
                >
                  {task.key}
                </Link>
                <Badge variant="outline">{t(TASK_STATUS_LABEL_KEYS[task.status])}</Badge>
              </div>
              <span className="break-words">{task.title}</span>
              <span className="text-xs text-muted-foreground">
                {t('tickets.taskLogged', { time: formatDuration(task.logged_minutes, t) })}
              </span>
            </li>
          ))}
        </ul>
      )}
      <p className="text-muted-foreground">
        {t('tickets.loggedTotal', { time: formatDuration(ticket.logged_minutes, t) })}
      </p>
      <CreateTaskDialog ticketKey={ticket.key} open={creating} onOpenChange={setCreating} />
    </section>
  );
}

/** The files that hang on the ticket itself, and the picker that adds one to it. Files of a message are shown with it. */
function TicketFiles({ ticket }: { ticket: TicketDetailDto }) {
  const t = useT();
  const can = useCan();
  // The client reads these files, so adding one is a reply to it (docs/permissions.md).
  const canPublish = can('tickets_work') && can('tickets_reply');
  const upload = useUploadTicketFiles();
  const files = ticket.attachments.filter((file) => file.message_id === null);

  return (
    <section aria-labelledby="ticket-files-title" className="flex flex-col gap-3">
      <h2 id="ticket-files-title" className="text-sm font-semibold">
        {t('portal.filesOnTicket')}
      </h2>
      {files.length === 0 ? (
        <p className="text-muted-foreground">{t('portal.noFiles')}</p>
      ) : (
        <AttachmentList attachments={files} />
      )}
      {canPublish ? (
        <AttachmentPicker
          id="ticket-side-files"
          disabled={upload.isPending}
          onFiles={(incoming) => {
            const { accepted, rejected } = checkFiles(incoming, ticket.attachments.length);
            if (rejected.length > 0) {
              toast.error(t('portal.filesNotAdded', { list: describeRejections(rejected, t) }));
            }
            if (accepted.length > 0) {
              upload.mutate(
                { key: ticket.key, files: accepted },
                {
                  onSuccess: (refused) => {
                    if (refused.length > 0) {
                      toast.error(
                        t('portal.filesNotAdded', { list: describeRejections(refused, t) }),
                      );
                    } else {
                      toast.success(t('portal.fileAdded'));
                    }
                  },
                },
              );
            }
          }}
        />
      ) : null}
    </section>
  );
}

/** The fields that a `ticket.updated` row names, in the words of the screens. */
const CHANGED_FIELD_LABEL_KEYS: Record<string, MessageKey> = {
  title: 'common.title',
  description: 'common.description',
  steps_to_reproduce: 'portal.stepsLabel',
  expected_behavior: 'portal.expectedLabel',
  actual_behavior: 'portal.actualLabel',
  environment: 'portal.environmentLabel',
  status: 'common.status',
  priority: 'tasks.priorityLabel',
  kind: 'common.type',
  project: 'common.project',
  assignee_id: 'tickets.assignee',
};

/** The names of the fields that an activity row of `ticket.updated` changed (its `changes`), in the words of the screens. */
function changedFieldNames(data: Record<string, unknown>, t: Translate): string[] {
  const changes = data.changes;
  if (typeof changes !== 'object' || changes === null) {
    return [];
  }
  return Object.keys(changes).map((field) => {
    const key = CHANGED_FIELD_LABEL_KEYS[field];
    return key ? t(key) : field;
  });
}

/**
 * The activity of this ticket: the rows logged under it, its messages and files included, read in one request by its key
 * (`GET /activity?entity_key=TK-…`). "Load more" reads the next page of that same request.
 */
function TicketActivity({ ticket }: { ticket: TicketDetailDto }) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const feed = useActivity({ entity_key: ticket.key });
  const rows = feed.data?.pages.flatMap((page) => page.items) ?? [];
  const actionLabel = (action: string): string => {
    const key: MessageKey | undefined = ACTIVITY_ACTION_LABEL_KEYS[action];
    return key ? t(key) : action;
  };

  return (
    <section aria-labelledby="ticket-activity-title" className="flex flex-col gap-3">
      <h2 id="ticket-activity-title" className="text-sm font-semibold">
        {t('tasks.activity')}
      </h2>
      {feed.isSuccess && rows.length === 0 && !feed.hasNextPage ? (
        <p className="text-muted-foreground">{t('tasks.noActivity')}</p>
      ) : null}
      {rows.length > 0 ? (
        <ol className="flex flex-col gap-3">
          {rows.map((row) => {
            const fields = row.action === 'ticket.updated' ? changedFieldNames(row.data, t) : [];
            return (
              <li key={row.id} className="flex flex-col gap-1">
                <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
                  <span>{formatDateTime(row.at, locale, viewer.timezone)}</span>
                  <ViaBadge via={row.via} clientLabel={row.client_label} />
                </div>
                <span>{actionLabel(row.action)}</span>
                {fields.length > 0 ? (
                  <span className="text-xs text-muted-foreground">
                    {t('tickets.changedFields', { fields: fields.join(', ') })}
                  </span>
                ) : null}
                <span className="text-xs text-muted-foreground">
                  {row.actor_name ?? (row.via === 'system' ? t('via.system') : t('common.unknown'))}
                </span>
              </li>
            );
          })}
        </ol>
      ) : null}
      {feed.hasNextPage ? (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="self-start"
          disabled={feed.isFetchingNextPage}
          onClick={() => {
            void feed.fetchNextPage();
          }}
        >
          {t('common.loadMore')}
        </Button>
      ) : null}
    </section>
  );
}
