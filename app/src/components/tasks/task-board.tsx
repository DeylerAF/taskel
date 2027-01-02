'use client';

import {
  DndContext,
  DragOverlay,
  KeyboardSensor,
  PointerSensor,
  rectIntersection,
  useDndContext,
  useDraggable,
  useDroppable,
  useSensor,
  useSensors,
  type Announcements,
  type DragEndEvent,
} from '@dnd-kit/core';
import { Plus } from 'lucide-react';
import { useMemo, useRef, useState, type KeyboardEvent, type MutableRefObject } from 'react';
import { toast } from 'sonner';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { useTaskSheet } from '@/hooks/use-task-sheet';
import { useCreateTask, useUpdateTask } from '@/hooks/use-tasks';
import { errorMessageKey } from '@/lib/api/errors';
import { useCan } from '@/lib/auth/auth-provider';
import { formatDay } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { TASK_PRIORITY_LABEL_KEYS, TASK_STATUS_LABEL_KEYS } from '@/lib/labels';
import { boundedText } from '@/lib/validation';
import { cn } from '@/lib/utils';
import { z } from '@/lib/zod';
import { TASK_STATUSES } from '@/lib/work';
import type { TaskDto, TaskStatus } from '@/types/api';

// The board of a project: one column per status, a card per task (docs/milestones/M2-work-and-mcp.md, App).
// With the pointer, a card is dragged onto a column (dnd-kit). With the keyboard: Space picks the card up, the left and
// right arrows choose the target column (highlighted and announced), Space drops it there and Escape cancels. The board
// handles the arrows, the drop and the cancel itself: dnd-kit's keyboard moves scroll the board instead of moving the card
// when the target is off screen, and dnd-kit reports a keyboard drop only after the card has moved. The status select of
// the task detail changes a status without dragging.

function isTaskStatus(value: unknown): value is TaskStatus {
  return typeof value === 'string' && (TASK_STATUSES as readonly string[]).includes(value);
}

/** What a card does with the keyboard while it is dragged. */
interface KeyboardDrag {
  step: (task: TaskDto, direction: 1 | -1) => void;
  drop: (task: TaskDto) => void;
  cancel: (task: TaskDto) => void;
}

export function TaskBoard({
  projectKey,
  tasks,
  locked,
}: {
  projectKey: string;
  tasks: TaskDto[];
  /** No new tasks (an archived project, or somebody who only reads): the columns show their cards, but no quick add. */
  locked: boolean;
}) {
  const t = useT();
  const update = useUpdateTask();
  // The column a keyboard drag has chosen. It is read when the card is dropped; the state only highlights it.
  const keyboardColumnRef = useRef<TaskStatus | null>(null);
  const [keyboardColumn, setKeyboardColumn] = useState<TaskStatus | null>(null);
  const [live, setLive] = useState('');
  const boardRef = useRef<HTMLDivElement>(null);
  // Set when a drag ends, so the click that the same pointer release may send does not open the card's sheet.
  const justDragged = useRef(false);

  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 6 } }),
    // The sensor starts the keyboard drag (Space); the board handles everything else.
    useSensor(KeyboardSensor, {
      coordinateGetter: () => undefined,
      keyboardCodes: { start: ['Space'], cancel: ['Escape'], end: ['Space'] },
    }),
  );

  const byStatus = useMemo(() => {
    const groups = new Map<TaskStatus, TaskDto[]>(TASK_STATUSES.map((status) => [status, []]));
    for (const task of tasks) {
      groups.get(task.status)?.push(task);
    }
    return groups;
  }, [tasks]);

  const tasksByKey = useMemo(() => new Map(tasks.map((task) => [task.key, task])), [tasks]);

  const statusName = (value: unknown): string =>
    isTaskStatus(value) ? t(TASK_STATUS_LABEL_KEYS[value]) : '';

  function clearKeyboardColumn() {
    keyboardColumnRef.current = null;
    setKeyboardColumn(null);
  }

  /** Keeps the click of the same release from opening the card. */
  function guardClick() {
    justDragged.current = true;
    window.setTimeout(() => {
      justDragged.current = false;
    }, 0);
  }

  const keyboard: KeyboardDrag = {
    step(task, direction) {
      const current = keyboardColumnRef.current ?? task.status;
      const next = TASK_STATUSES[TASK_STATUSES.indexOf(current) + direction];
      if (!next) {
        return;
      }
      keyboardColumnRef.current = next;
      setKeyboardColumn(next);
      setLive(t('tasks.dragOver', { key: task.key, status: statusName(next) }));
      boardRef.current
        ?.querySelector<HTMLElement>(`section[data-status="${next}"]`)
        ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    },
    drop(task) {
      const target = keyboardColumnRef.current;
      clearKeyboardColumn();
      guardClick();
      if (target === null || target === task.status) {
        setLive(t('tasks.dragNoTarget', { key: task.key }));
        return;
      }
      setLive(t('tasks.dragDropped', { key: task.key, status: statusName(target) }));
      update.mutate(
        { key: task.key, body: { status: target } },
        {
          onSuccess: () =>
            toast.success(t('tasks.moved', { key: task.key, status: statusName(target) })),
          onError: (error) => toast.error(t(errorMessageKey(error))),
        },
      );
    },
    cancel(task) {
      clearKeyboardColumn();
      guardClick();
      setLive(t('tasks.dragCancelled', { key: task.key, status: statusName(task.status) }));
    },
  };

  const announcements: Announcements = {
    onDragStart({ active }) {
      const task = tasksByKey.get(String(active.id));
      return t('tasks.dragPicked', { key: String(active.id), status: statusName(task?.status) });
    },
    onDragOver({ active, over }) {
      if (!over) {
        return t('tasks.dragNoTarget', { key: String(active.id) });
      }
      return t('tasks.dragOver', { key: String(active.id), status: statusName(over.id) });
    },
    onDragEnd({ active, over }) {
      if (!over) {
        return t('tasks.dragNoTarget', { key: String(active.id) });
      }
      return t('tasks.dragDropped', { key: String(active.id), status: statusName(over.id) });
    },
    onDragCancel({ active }) {
      const task = tasksByKey.get(String(active.id));
      return t('tasks.dragCancelled', { key: String(active.id), status: statusName(task?.status) });
    },
  };

  function handleDragStart() {
    clearKeyboardColumn();
  }

  /** The pointer drop: the card goes to the column it overlaps (a keyboard drop is handled by `keyboard.drop`). */
  function handleDragEnd(event: DragEndEvent) {
    const task = tasksByKey.get(String(event.active.id));
    const target = event.over?.id;
    guardClick();
    clearKeyboardColumn();
    if (!task || !isTaskStatus(target) || target === task.status) {
      return;
    }
    update.mutate(
      { key: task.key, body: { status: target } },
      {
        onSuccess: () =>
          toast.success(t('tasks.moved', { key: task.key, status: statusName(target) })),
        onError: (error) => toast.error(t(errorMessageKey(error))),
      },
    );
  }

  return (
    <>
      <DndContext
        sensors={sensors}
        collisionDetection={rectIntersection}
        accessibility={{
          announcements,
          screenReaderInstructions: { draggable: t('tasks.dragInstructions') },
        }}
        onDragStart={handleDragStart}
        onDragEnd={handleDragEnd}
        onDragCancel={() => {
          guardClick();
          clearKeyboardColumn();
        }}
      >
        <div ref={boardRef} className="flex gap-3 overflow-x-auto pb-2" data-testid="task-board">
          {TASK_STATUSES.map((status) => (
            <BoardColumn
              key={status}
              status={status}
              tasks={byStatus.get(status) ?? []}
              projectKey={projectKey}
              locked={locked}
              highlighted={keyboardColumn === status}
              justDragged={justDragged}
              pending={update.isPending ? update.variables?.key : undefined}
              keyboard={keyboard}
            />
          ))}
        </div>
        <BoardOverlay tasksByKey={tasksByKey} />
      </DndContext>
      <p aria-live="polite" className="sr-only">
        {live}
      </p>
    </>
  );
}

/** The copy of the dragged card that follows the pointer. It reads the drag state of dnd-kit, so it clears with it. */
function BoardOverlay({ tasksByKey }: { tasksByKey: Map<string, TaskDto> }) {
  const { active } = useDndContext();
  const task = active ? tasksByKey.get(String(active.id)) : undefined;

  return <DragOverlay>{task ? <CardFace task={task} overlay /> : null}</DragOverlay>;
}

function BoardColumn({
  status,
  tasks,
  projectKey,
  locked,
  highlighted,
  justDragged,
  pending,
  keyboard,
}: {
  status: TaskStatus;
  tasks: TaskDto[];
  projectKey: string;
  locked: boolean;
  highlighted: boolean;
  justDragged: MutableRefObject<boolean>;
  pending: string | undefined;
  keyboard: KeyboardDrag;
}) {
  const t = useT();
  const { setNodeRef, isOver } = useDroppable({ id: status });
  const [adding, setAdding] = useState(false);

  return (
    <section
      ref={setNodeRef}
      aria-label={t(TASK_STATUS_LABEL_KEYS[status])}
      data-status={status}
      className={cn(
        'flex w-64 shrink-0 flex-col gap-2 rounded-xl border border-border bg-muted/40 p-2 transition-colors',
        (isOver || highlighted) && 'border-primary bg-accent',
      )}
    >
      <header className="flex items-center justify-between gap-2 px-1 py-1">
        <h2 className="text-sm font-semibold">{t(TASK_STATUS_LABEL_KEYS[status])}</h2>
        <span
          className="text-xs text-muted-foreground"
          aria-label={t(tasks.length === 1 ? 'tasks.columnCountOne' : 'tasks.columnCount', {
            count: tasks.length,
          })}
        >
          {tasks.length}
        </span>
      </header>
      <ul className="flex flex-col gap-2">
        {tasks.map((task) => (
          <li key={task.id}>
            <DraggableCard
              task={task}
              justDragged={justDragged}
              pending={pending === task.key}
              keyboard={keyboard}
            />
          </li>
        ))}
      </ul>
      {tasks.length === 0 && !adding ? (
        <p className="px-1 text-xs text-muted-foreground">{t('tasks.boardEmpty')}</p>
      ) : null}
      {locked ? null : adding ? (
        <QuickAddForm projectKey={projectKey} status={status} onDone={() => setAdding(false)} />
      ) : (
        <Button
          variant="ghost"
          size="sm"
          className="justify-start text-muted-foreground"
          onClick={() => setAdding(true)}
        >
          <Plus aria-hidden="true" />
          {t('tasks.quickAdd')}
        </Button>
      )}
    </section>
  );
}

/** A title typed in a column: the task is created in that column's status. */
function QuickAddForm({
  projectKey,
  status,
  onDone,
}: {
  projectKey: string;
  status: TaskStatus;
  onDone: () => void;
}) {
  const t = useT();
  const create = useCreateTask();
  const [title, setTitle] = useState('');
  const [error, setError] = useState<string | null>(null);
  const schema = useMemo(
    () => z.object({ title: boundedText(1, 200, t('validation.titleLength')) }),
    [t],
  );

  function submit() {
    const parsed = schema.safeParse({ title });
    if (!parsed.success) {
      setError(parsed.error.issues[0]?.message ?? t('validation.titleLength'));
      return;
    }
    create.mutate(
      { project: projectKey, title: parsed.data.title, status },
      {
        onSuccess: () => {
          setTitle('');
          setError(null);
          toast.success(t('tasks.created'));
        },
        onError: (failure) => toast.error(t(errorMessageKey(failure))),
      },
    );
  }

  return (
    <form
      className="flex flex-col gap-2 rounded-lg border border-border bg-card p-2"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          onDone();
        }
      }}
    >
      <Input
        autoFocus
        aria-label={t('tasks.quickAddPlaceholder')}
        placeholder={t('tasks.quickAddPlaceholder')}
        value={title}
        aria-invalid={error ? true : undefined}
        onChange={(event) => setTitle(event.target.value)}
      />
      {error ? <p className="text-xs text-destructive">{error}</p> : null}
      <div className="flex justify-end gap-2">
        <Button type="button" variant="ghost" size="sm" onClick={onDone}>
          {t('common.cancel')}
        </Button>
        <Button type="submit" size="sm" disabled={create.isPending}>
          {t('tasks.quickAddSubmit')}
        </Button>
      </div>
    </form>
  );
}

function DraggableCard({
  task,
  justDragged,
  pending,
  keyboard,
}: {
  task: TaskDto;
  justDragged: MutableRefObject<boolean>;
  pending: boolean;
  keyboard: KeyboardDrag;
}) {
  const sheet = useTaskSheet();
  const canWork = useCan()('tasks_work');
  const { attributes, listeners, setNodeRef, transform, isDragging } = useDraggable({
    id: task.key,
    disabled: !canWork,
    data: { status: task.status },
  });
  // The drag sensor's keydown handler starts a keyboard drag on Space.
  const startKeyDown = (
    listeners as { onKeyDown?: (event: KeyboardEvent<HTMLElement>) => void } | undefined
  )?.onKeyDown;

  return (
    <div
      ref={setNodeRef}
      {...attributes}
      {...listeners}
      onKeyDown={(event) => {
        if (isDragging) {
          // A keyboard drag is running: the arrows choose the column, Space drops the card, Escape cancels.
          if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
            event.preventDefault();
            keyboard.step(task, event.key === 'ArrowRight' ? 1 : -1);
          } else if (event.code === 'Space') {
            event.preventDefault();
            keyboard.drop(task);
          } else if (event.key === 'Escape') {
            keyboard.cancel(task);
          }
          return;
        }
        startKeyDown?.(event);
        if (event.key === 'Enter') {
          // Enter opens the card, as a click does.
          sheet.open(task.key);
        }
      }}
      onClick={() => {
        if (!isDragging && !justDragged.current) {
          sheet.open(task.key);
        }
      }}
      style={{
        transform: transform ? `translate3d(${transform.x}px, ${transform.y}px, 0)` : undefined,
      }}
      className={cn(
        canWork ? 'cursor-grab touch-none' : 'cursor-pointer',
        'rounded-lg border border-border bg-card p-3 text-left text-sm shadow-xs outline-none focus-visible:ring-3 focus-visible:ring-ring/50',
        isDragging && 'opacity-40',
        pending && 'opacity-60',
      )}
    >
      <CardFace task={task} />
    </div>
  );
}

function CardFace({ task, overlay = false }: { task: TaskDto; overlay?: boolean }) {
  const t = useT();
  const { locale } = useI18n();

  return (
    <div
      className={cn(
        'flex flex-col gap-2 rounded-lg border border-border bg-card p-3 text-sm',
        overlay && 'w-60 shadow-md',
      )}
    >
      <div className="flex items-center justify-between gap-2">
        <span className="font-mono text-xs font-medium">{task.key}</span>
        <Badge
          variant={task.priority === 'urgent' || task.priority === 'high' ? 'default' : 'outline'}
        >
          {t(TASK_PRIORITY_LABEL_KEYS[task.priority])}
        </Badge>
      </div>
      <p className="line-clamp-2 font-medium break-words">{task.title}</p>
      <div className="flex flex-wrap items-center justify-between gap-x-2 gap-y-1 text-xs text-muted-foreground">
        <span className="min-w-0 truncate">{task.assignee_name ?? t('tasks.assigneeNone')}</span>
        {task.due_date ? (
          <span className="whitespace-nowrap">{formatDay(task.due_date, locale)}</span>
        ) : null}
      </div>
    </div>
  );
}
