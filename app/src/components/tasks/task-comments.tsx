'use client';

import { useRef, useState, type KeyboardEvent } from 'react';
import { toast } from 'sonner';
import { MarkdownText } from '@/components/common/markdown-text';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import { useEarlierItems } from '@/hooks/use-earlier-items';
import { useAddTaskComment } from '@/hooks/use-tasks';
import { errorMessageKey } from '@/lib/api/errors';
import { listEarlierTaskComments } from '@/lib/api/tasks';
import { formatDateTime } from '@/lib/format';
import { useCan, useCurrentUser } from '@/lib/auth/auth-provider';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import type { TaskCommentDto } from '@/types/api';

/** The comment limit of the server: 1 to 20 000 characters after trimming. */
const COMMENT_LIMIT = 20000;

/**
 * The comments of a task, oldest first, and the box that adds one (docs/milestones/M2-work-and-mcp.md, App). The detail carries
 * the newest comments; "Show earlier comments" loads the older ones, and the notice says how many the task has in all while
 * some are left out.
 */
export function TaskComments({
  taskKey,
  comments,
  total,
}: {
  taskKey: string;
  comments: TaskCommentDto[];
  total: number;
}) {
  const t = useT();
  const { locale } = useI18n();
  const viewer = useCurrentUser();
  const canWork = useCan()('tasks_work');
  const add = useAddTaskComment();
  const list = useRef<HTMLUListElement>(null);
  const earlier = useEarlierItems({
    newest: comments,
    total,
    loadPage: (before) => listEarlierTaskComments(taskKey, before),
    list,
  });
  const [draft, setDraft] = useState('');
  const [tooLong, setTooLong] = useState(false);

  function submit() {
    const body = draft.trim();
    if (body === '' || body.length > COMMENT_LIMIT) {
      setTooLong(body.length > COMMENT_LIMIT);
      return;
    }
    add.mutate(
      { key: taskKey, body: { body } },
      {
        onSuccess: () => {
          setDraft('');
          setTooLong(false);
        },
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  }

  return (
    <div className="flex flex-col gap-4">
      {earlier.hasEarlier ? (
        <>
          <p className="text-sm text-muted-foreground">
            {t('tasks.commentsTruncated', { shown: earlier.items.length, total })}
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="self-start"
            disabled={earlier.loading}
            onClick={() => {
              earlier.showEarlier().catch((error: unknown) => {
                toast.error(t(errorMessageKey(error)));
              });
            }}
          >
            {earlier.loading ? t('common.loading') : t('tasks.showEarlierComments')}
          </Button>
        </>
      ) : null}
      {earlier.items.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('tasks.noComments')}</p>
      ) : (
        <ul ref={list} className="flex flex-col gap-3">
          {earlier.items.map((comment) => (
            <li
              key={comment.id}
              className="flex flex-col gap-1 rounded-lg border border-border p-3"
            >
              <div className="flex flex-wrap items-baseline gap-x-2 text-xs text-muted-foreground">
                <span className="font-medium text-foreground">
                  {comment.author_name ?? t('common.unknown')}
                </span>
                <span>{formatDateTime(comment.created_at, locale, viewer.timezone)}</span>
              </div>
              <MarkdownText text={comment.body} />
            </li>
          ))}
        </ul>
      )}
      {canWork ? (
        <form
          className="flex flex-col gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          <Label htmlFor="task-comment">{t('tasks.commentLabel')}</Label>
          <Textarea
            id="task-comment"
            value={draft}
            aria-invalid={tooLong ? true : undefined}
            aria-describedby="task-comment-hint"
            onChange={(event) => setDraft(event.target.value)}
            onKeyDown={(event: KeyboardEvent<HTMLTextAreaElement>) => {
              if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
                event.preventDefault();
                submit();
              }
            }}
          />
          <p id="task-comment-hint" className="text-xs text-muted-foreground">
            {tooLong ? t('tasks.commentTooLong') : t('tasks.commentHint')}
          </p>
          <div className="flex justify-end">
            <Button type="submit" size="sm" disabled={add.isPending || draft.trim() === ''}>
              {t('tasks.commentSend')}
            </Button>
          </div>
        </form>
      ) : null}
    </div>
  );
}
