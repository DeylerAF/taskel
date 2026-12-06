'use client';

import { type ReactNode, useId, useState } from 'react';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Skeleton } from '@/components/ui/skeleton';
import { useT } from '@/lib/i18n/i18n-provider';
import { INK_SECONDARY } from '@/lib/reports/palette';
import { cn } from '@/lib/utils';

/** The props of a chart card. A card owns the title, the notice, the states and the table view of its figures. */
export interface ChartCardProps {
  title: string;
  description?: string;
  /** What a screen reader hears in place of the picture: the figures the chart shows, in words. */
  summary: string;
  /** No figure above zero: the card shows the empty state and no picture or table. */
  empty: boolean;
  /** The reason the chart shows less than the report holds (a cut, a truncated report). */
  notice?: string | null;
  /** The first answer is still on its way. */
  loading: boolean;
  /** The translated message of a failed request. */
  error: string | null;
  /** Earlier figures are on screen while the new ones load: the picture is held, faded. */
  dimmed: boolean;
  /** The picture, of `height` pixels. The table view takes the same height. */
  height: number;
  chart: ReactNode;
  /** The same figures as a table: the accessible twin of the picture, and the way to read every value. */
  table: ReactNode;
  legend?: ReactNode;
}

/**
 * A chart with its title, its description and its table view (docs/milestones/M4-dashboard.md, App; the dataviz method). The
 * table holds every figure, so a value is never reachable through colour or a hover alone. The picture is one figure with the
 * summary as its description.
 */
export function ChartCard({
  title,
  description,
  summary,
  empty,
  notice,
  loading,
  error,
  dimmed,
  height,
  chart,
  table,
  legend,
}: ChartCardProps) {
  const t = useT();
  const titleId = useId();
  const summaryId = useId();
  const [asTable, setAsTable] = useState(false);
  const hasFigures = !empty && !loading && error === null;

  return (
    <Card size="sm" className="h-full">
      <CardContent className="flex min-w-0 flex-col gap-3">
        <div className="flex items-start justify-between gap-3">
          <div className="flex min-w-0 flex-col gap-0.5">
            <h3 id={titleId} className="text-sm font-semibold">
              {title}
            </h3>
            {description ? (
              <p className="text-xs" style={{ color: INK_SECONDARY }}>
                {description}
              </p>
            ) : null}
          </div>
          {hasFigures ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              aria-pressed={asTable}
              className="shrink-0"
              onClick={() => setAsTable((current) => !current)}
            >
              {asTable ? t('dashboard.chart.showChart') : t('dashboard.chart.showTable')}
            </Button>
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
          <Skeleton className="w-full" style={{ height }} />
        ) : empty ? (
          <p className="text-sm text-muted-foreground">{t('dashboard.chart.empty')}</p>
        ) : asTable ? (
          <div className="overflow-y-auto" style={{ maxHeight: height }}>
            {table}
          </div>
        ) : (
          <figure
            aria-labelledby={titleId}
            aria-describedby={summaryId}
            className={cn(
              'm-0 flex min-w-0 flex-col gap-3 transition-opacity',
              dimmed && 'opacity-60',
            )}
          >
            <p id={summaryId} className="sr-only">
              {summary}
            </p>
            <div className="min-w-0" style={{ height }}>
              {chart}
            </div>
            {legend}
          </figure>
        )}
      </CardContent>
    </Card>
  );
}
