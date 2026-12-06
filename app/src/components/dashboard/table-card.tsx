'use client';

import type { ReactNode } from 'react';
import { Card, CardContent } from '@/components/ui/card';
import { Skeleton } from '@/components/ui/skeleton';
import { INK_SECONDARY } from '@/lib/reports/palette';
import { cn } from '@/lib/utils';

/** A list of figures in a card: a title, what the list holds, its notice and its states. */
export function TableCard({
  title,
  description,
  notice,
  loading,
  error,
  empty,
  emptyText,
  dimmed,
  children,
}: {
  title: string;
  description?: string;
  notice?: string | null;
  loading: boolean;
  error: string | null;
  empty: boolean;
  emptyText: string;
  dimmed: boolean;
  children: ReactNode;
}) {
  return (
    <Card size="sm" className="h-full">
      <CardContent className="flex min-w-0 flex-col gap-3">
        <div className="flex flex-col gap-0.5">
          <h3 className="text-sm font-semibold">{title}</h3>
          {description ? (
            <p className="text-xs" style={{ color: INK_SECONDARY }}>
              {description}
            </p>
          ) : null}
        </div>
        {notice ? (
          <p className="text-xs" style={{ color: INK_SECONDARY }}>
            {notice}
          </p>
        ) : null}
        {error !== null ? (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        ) : loading ? (
          <Skeleton className="h-24 w-full" />
        ) : empty ? (
          <p className="text-sm text-muted-foreground">{emptyText}</p>
        ) : (
          <div className={cn('min-w-0 transition-opacity', dimmed && 'opacity-60')}>{children}</div>
        )}
      </CardContent>
    </Card>
  );
}
