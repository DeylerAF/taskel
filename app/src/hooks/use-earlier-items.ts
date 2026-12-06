'use client';

import { type RefObject, useLayoutEffect, useRef, useState } from 'react';

type Entry = { id: string };

/**
 * A thread whose detail carries only its newest part (the messages of a ticket, the comments of a task), shown with the older
 * items that the reader asked for. `newest` is that part, oldest first; `total` counts every item of the thread, so the older
 * items are still to come while `items` is shorter. `showEarlier` asks for the page of items older than the oldest one shown,
 * through `loadPage`, which answers those items oldest first. `list` is the element that holds the items (its children are the
 * items, one each).
 *
 * The newest part moves forward as items arrive. The items it leaves behind join the older ones, so the thread stays one run
 * without a gap. When the newest part does not start among the items already shown (a whole page arrived since they were
 * loaded), the older items are dropped and the reader asks for them again.
 *
 * A page that comes in above the screen would push the items the reader looks at down. The first item shown keeps its place on
 * the screen: the box that scrolls the list moves by the height that the page added.
 */
export function useEarlierItems<T extends Entry>({
  newest,
  total,
  loadPage,
  list,
}: {
  newest: T[];
  total: number;
  loadPage: (before: string) => Promise<T[]>;
  list: RefObject<HTMLElement | null>;
}) {
  const [seen, setSeen] = useState(newest);
  const [older, setOlder] = useState<T[]>([]);
  const [loading, setLoading] = useState(false);
  const place = useRef<{ node: HTMLElement; top: number } | null>(null);

  // The newest part changed since the last render: keep what it left behind. Setting state while rendering, and only when the
  // value changed, is the way React documents for a value that follows a prop.
  if (newest !== seen) {
    setSeen(newest);
    setOlder(keptOlder(older, seen, newest));
  }

  const items = older.length === 0 ? newest : [...older, ...newest];
  const shown = items.length;
  const hasEarlier = total > shown;

  // A page was added: the first item shown goes back to the place it had on the screen.
  useLayoutEffect(() => {
    const saved = place.current;
    place.current = null;
    if (saved?.node.isConnected) {
      const moved = saved.node.getBoundingClientRect().top - saved.top;
      if (moved !== 0) {
        scrollerOf(saved.node).scrollTop += moved;
      }
    }
  }, [shown]);

  async function showEarlier(): Promise<void> {
    const before = items[0]?.id;
    if (before === undefined || loading) {
      return;
    }
    setLoading(true);
    try {
      const page = await loadPage(before);
      if (page.length > 0) {
        const first = list.current?.querySelector<HTMLElement>(':scope > *') ?? null;
        place.current = first ? { node: first, top: first.getBoundingClientRect().top } : null;
        setOlder((current) => withOlder(page, current));
      }
    } finally {
      setLoading(false);
    }
  }

  return { items, hasEarlier, loading, showEarlier };
}

/**
 * The older items to keep when the newest part moves from `previous` to `next` (both oldest first). The items of `previous`
 * before the first item of `next` are older than it and still in the thread, so they join the older items. When `next` does
 * not start among the items of `previous`, the items between the two are unknown, and the older items are dropped.
 */
function keptOlder<T extends Entry>(older: T[], previous: T[], next: T[]): T[] {
  if (next.length === 0) {
    return [];
  }
  if (previous.length === 0) {
    return older;
  }
  const start = previous.findIndex((item) => item.id === next[0]?.id);
  if (start === -1) {
    return [];
  }
  return [...older, ...previous.slice(0, start)];
}

/** The page added in front of the older items already shown, without an item twice. */
function withOlder<T extends Entry>(page: T[], current: T[]): T[] {
  const known = new Set(current.map((item) => item.id));
  return [...page.filter((item) => !known.has(item.id)), ...current];
}

/** The nearest ancestor that scrolls up and down, or the page itself. */
function scrollerOf(node: HTMLElement): HTMLElement {
  for (let parent = node.parentElement; parent; parent = parent.parentElement) {
    const { overflowY } = getComputedStyle(parent);
    if (
      (overflowY === 'auto' || overflowY === 'scroll') &&
      parent.scrollHeight > parent.clientHeight
    ) {
      return parent;
    }
  }
  return document.documentElement;
}
