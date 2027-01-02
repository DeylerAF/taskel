'use client';

import Link from 'next/link';
import { useState, type ReactNode } from 'react';
import { toast } from 'sonner';
import { ActivityList } from '@/components/activity/activity-list';
import { FieldError } from '@/components/common/field-error';
import { MarkdownText } from '@/components/common/markdown-text';
import { TaskComments } from '@/components/tasks/task-comments';
import { TaskTime } from '@/components/time/task-time';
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
import { Skeleton } from '@/components/ui/skeleton';
import { Textarea } from '@/components/ui/textarea';
import { useActivity } from '@/hooks/use-activity';
import { useProject } from '@/hooks/use-projects';
import { useTask, useUpdateTask } from '@/hooks/use-tasks';
import { useUsers } from '@/hooks/use-users';
import { ApiError } from '@/lib/api/client';
import { errorMessageKey, errorMessageKeyWith } from '@/lib/api/errors';
import { useCan } from '@/lib/auth/auth-provider';
import { useT } from '@/lib/i18n/i18n-provider';
import {
  TASK_KIND_LABEL_KEYS,
  TASK_PRIORITY_LABEL_KEYS,
  TASK_STATUS_LABEL_KEYS,
} from '@/lib/labels';
import { staffTicketHref } from '@/lib/tickets';
import { isOneOf, charCount } from '@/lib/validation';
import { projectKeyOf, TASK_KINDS, TASK_PRIORITIES, TASK_STATUSES } from '@/lib/work';
import type { UpdateTask } from '@/types/api';

/** Limits of the server (docs/milestones/M2-work-and-mcp.md, Text limits). */
const TITLE_LIMIT = 200;
const DESCRIPTION_LIMIT = 50000;
const ESTIMATE_LIMIT = 600000;

/**
 * A task: its title, description and fields, its time, comments and activity. The sheet and the page show the same
 * content. Every field saves when it changes, so the status can be set here without dragging a card (docs/
 * milestones/M2-work-and-mcp.md, App).
 */
export function TaskDetail({ taskKey, variant }: { taskKey: string; variant: 'sheet' | 'page' }) {
  const t = useT();
  const task = useTask(taskKey);
  const project = useProject(projectKeyOf(taskKey));
  const update = useUpdateTask();
  const canWork = useCan()('tasks_work');
  const locked = update.isPending || !canWork;
  const people = useUsers({ kind: 'staff', active: true, limit: 200 });
  const activity = useActivity({ entity_key: taskKey });
  const [editingDescription, setEditingDescription] = useState(false);
  const [draft, setDraft] = useState('');

  if (task.isError) {
    const notFound = task.error instanceof ApiError && task.error.code === 'not_found';
    return (
      <p role="alert" className="text-sm text-destructive">
        {t(notFound ? 'tasks.notFound' : errorMessageKey(task.error))}
      </p>
    );
  }
  const current = task.data;
  if (!current) {
    return <Skeleton className="h-64 w-full" />;
  }

  const archived = project.data?.is_archived ?? false;

  function patch(body: UpdateTask, onDone?: () => void) {
    update.mutate(
      { key: current?.key ?? taskKey, body },
      {
        onSuccess: () => onDone?.(),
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

  const activityRows = activity.data?.pages.flatMap((page) => page.items) ?? [];

  return (
    <div className="flex min-w-0 flex-col gap-6">
      <header className="flex flex-col gap-2">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-muted-foreground">
          <span className="font-mono font-medium text-foreground">{current.key}</span>
          <span aria-hidden="true">·</span>
          <Link
            href={`/projects/view/?key=${encodeURIComponent(current.project_key)}`}
            className="underline-offset-4 hover:underline"
          >
            {current.project_name}
          </Link>
          {current.ticket_key ? (
            <>
              <span aria-hidden="true">·</span>
              <Link
                href={staffTicketHref(current.ticket_key)}
                className="underline-offset-4 hover:underline"
              >
                {t('tasks.linkedTicket', { key: current.ticket_key })}
              </Link>
            </>
          ) : null}
          {variant === 'sheet' ? (
            <Link
              href={`/tasks/view/?key=${encodeURIComponent(current.key)}`}
              className="ml-auto underline-offset-4 hover:underline"
            >
              {t('tasks.openPage')}
            </Link>
          ) : null}
        </div>
        <TitleField
          key={`${current.id}:${current.updated_at}`}
          title={current.title}
          disabled={locked}
          onSave={(title) => patch({ title })}
        />
      </header>

      <div className="grid gap-4 sm:grid-cols-2">
        <FieldBox id="task-status" label={t('common.status')}>
          <Select
            value={current.status}
            disabled={locked}
            onValueChange={(next) => {
              if (isOneOf(TASK_STATUSES, next)) {
                patch({ status: next });
              }
            }}
          >
            <SelectTrigger id="task-status" className="w-full">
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
        </FieldBox>
        <FieldBox id="task-priority" label={t('tasks.priorityLabel')}>
          <Select
            value={current.priority}
            disabled={locked}
            onValueChange={(next) => {
              if (isOneOf(TASK_PRIORITIES, next)) {
                patch({ priority: next });
              }
            }}
          >
            <SelectTrigger id="task-priority" className="w-full">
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
        </FieldBox>
        <FieldBox id="task-kind" label={t('common.type')}>
          <Select
            value={current.kind}
            disabled={locked}
            onValueChange={(next) => {
              if (isOneOf(TASK_KINDS, next)) {
                patch({ kind: next });
              }
            }}
          >
            <SelectTrigger id="task-kind" className="w-full">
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
        </FieldBox>
        <FieldBox id="task-assignee" label={t('tasks.assigneeLabel')}>
          <Select
            value={current.assignee_id ?? 'none'}
            disabled={locked}
            onValueChange={(next) => patch({ assignee_id: next === 'none' ? null : next })}
          >
            <SelectTrigger id="task-assignee" className="w-full">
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
        </FieldBox>
        <EstimateField
          key={`estimate:${current.updated_at}`}
          minutes={current.estimate_minutes}
          disabled={locked}
          onSave={(minutes) => patch({ estimate_minutes: minutes })}
        />
        <FieldBox id="task-due" label={t('tasks.dueDateLabel')}>
          <Input
            id="task-due"
            type="date"
            value={current.due_date ?? ''}
            disabled={locked}
            onChange={(event) =>
              patch({ due_date: event.target.value === '' ? null : event.target.value })
            }
          />
        </FieldBox>
      </div>

      <section aria-labelledby="task-description-title" className="flex flex-col gap-2">
        <div className="flex items-center justify-between gap-2">
          <h3 id="task-description-title" className="text-sm font-semibold">
            {t('tasks.descriptionLabel')}
          </h3>
          {editingDescription || !canWork ? null : (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                setDraft(current.description);
                setEditingDescription(true);
              }}
            >
              {t('common.edit')}
            </Button>
          )}
        </div>
        {editingDescription ? (
          <DescriptionEditor
            draft={draft}
            onDraft={setDraft}
            saving={update.isPending}
            onCancel={() => setEditingDescription(false)}
            onSave={() => {
              if (charCount(draft) > DESCRIPTION_LIMIT) {
                return;
              }
              patch({ description: draft }, () => setEditingDescription(false));
            }}
          />
        ) : current.description.trim() === '' ? (
          <p className="text-sm text-muted-foreground">{t('tasks.descriptionEmpty')}</p>
        ) : (
          <MarkdownText text={current.description} className="text-sm" />
        )}
      </section>

      <Section title={t('tasks.time')}>
        <TaskTime task={current} archived={archived} />
      </Section>

      <Section title={t('tasks.comments')}>
        <TaskComments
          taskKey={current.key}
          comments={current.comments}
          total={current.comments_total}
        />
      </Section>

      <Section title={t('tasks.activity')}>
        {activity.isSuccess && activityRows.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('tasks.noActivity')}</p>
        ) : null}
        {activityRows.length > 0 ? <ActivityList items={activityRows} /> : null}
        {activity.hasNextPage ? (
          <Button
            variant="outline"
            size="sm"
            className="self-start"
            disabled={activity.isFetchingNextPage}
            onClick={() => {
              void activity.fetchNextPage();
            }}
          >
            {t('common.loadMore')}
          </Button>
        ) : null}
      </Section>
    </div>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-3">
      <h3 className="text-sm font-semibold">{title}</h3>
      {children}
    </section>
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

/** The title, saved when the field loses focus or Enter is pressed. A title is 1 to 200 characters. */
function TitleField({
  title,
  disabled,
  onSave,
}: {
  title: string;
  disabled: boolean;
  onSave: (title: string) => void;
}) {
  const t = useT();
  const [error, setError] = useState<string | null>(null);

  return (
    <div className="flex flex-col gap-1">
      <Label htmlFor="task-title" className="sr-only">
        {t('common.title')}
      </Label>
      <Input
        id="task-title"
        defaultValue={title}
        disabled={disabled}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? 'task-title-error' : undefined}
        className="h-auto px-1 py-1 text-lg font-semibold"
        onBlur={(event) => {
          const value = event.currentTarget.value.trim();
          if (value === '' || charCount(value) > TITLE_LIMIT) {
            setError(t('validation.titleLength'));
            return;
          }
          setError(null);
          if (value !== title) {
            onSave(value);
          }
        }}
        onKeyDown={(event) => {
          if (event.key === 'Enter') {
            event.currentTarget.blur();
          }
        }}
      />
      <FieldError id="task-title-error" message={error ?? undefined} />
    </div>
  );
}

/** The estimate in minutes: empty clears it. Saved when the field loses focus. */
function EstimateField({
  minutes,
  disabled,
  onSave,
}: {
  minutes: number | null;
  disabled: boolean;
  onSave: (minutes: number | null) => void;
}) {
  const t = useT();
  const [draft, setDraft] = useState(minutes === null ? '' : String(minutes));
  const [error, setError] = useState<string | null>(null);

  return (
    <FieldBox id="task-estimate" label={t('tasks.estimateLabel')}>
      <Input
        id="task-estimate"
        type="number"
        inputMode="numeric"
        min={0}
        max={ESTIMATE_LIMIT}
        value={draft}
        disabled={disabled}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? 'task-estimate-error' : undefined}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={() => {
          const value = draft.trim();
          if (value !== '' && (!/^\d+$/.test(value) || Number(value) > ESTIMATE_LIMIT)) {
            setError(t('validation.estimate'));
            return;
          }
          setError(null);
          const next = value === '' ? null : Number(value);
          if (next !== minutes) {
            onSave(next);
          }
        }}
      />
      <FieldError id="task-estimate-error" message={error ?? undefined} />
    </FieldBox>
  );
}

/** The description as Markdown text, edited in a box of its own with Save and Cancel. */
function DescriptionEditor({
  draft,
  onDraft,
  saving,
  onSave,
  onCancel,
}: {
  draft: string;
  onDraft: (value: string) => void;
  saving: boolean;
  onSave: () => void;
  onCancel: () => void;
}) {
  const t = useT();
  const tooLong = charCount(draft) > DESCRIPTION_LIMIT;

  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        onSave();
      }}
    >
      <Textarea
        id="task-description"
        aria-label={t('tasks.descriptionLabel')}
        aria-describedby="task-description-hint"
        aria-invalid={tooLong ? true : undefined}
        className="min-h-40 text-sm"
        value={draft}
        onChange={(event) => onDraft(event.target.value)}
      />
      <p id="task-description-hint" className="text-xs text-muted-foreground">
        {tooLong ? t('validation.descriptionLength') : t('tasks.descriptionHint')}
      </p>
      <div className="flex justify-end gap-2">
        <Button type="button" variant="ghost" size="sm" onClick={onCancel}>
          {t('common.cancel')}
        </Button>
        <Button type="submit" size="sm" disabled={saving || tooLong}>
          {saving ? t('common.saving') : t('common.save')}
        </Button>
      </div>
    </form>
  );
}
