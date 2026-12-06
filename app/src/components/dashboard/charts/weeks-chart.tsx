'use client';

import {
  Bar,
  BarChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
  type TooltipContentProps,
} from 'recharts';
import { formatDay } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { formatCount } from '@/lib/reports/format';
import {
  AXIS,
  GRID,
  HOVER,
  INK_MUTED,
  INK_SECONDARY,
  SURFACE,
  slotColor,
} from '@/lib/reports/palette';
import type { WeekRow } from '@/lib/reports/series';
import { ChartTooltipBox, type TooltipLine } from './chart-parts';

/**
 * Tickets created against resolved, per week (docs/milestones/M4-dashboard.md, App). Two categorical series with the first two
 * colour slots; the legend names them, and the tooltip lists both at the hovered week.
 */
export function WeeksChart({
  rows,
  height,
  createdLabel,
  resolvedLabel,
  axisLabel,
  measure,
}: {
  rows: WeekRow[];
  height: number;
  createdLabel: string;
  resolvedLabel: string;
  axisLabel: string;
  measure: string;
}) {
  return (
    <ResponsiveContainer width="100%" height={height}>
      <BarChart
        data={rows}
        margin={{ top: 8, right: 8, bottom: 26, left: 4 }}
        barCategoryGap="22%"
        barGap={2}
      >
        <CartesianGrid vertical={false} stroke={GRID} />
        <XAxis
          dataKey="label"
          interval="preserveStartEnd"
          minTickGap={12}
          tickLine={false}
          axisLine={{ stroke: AXIS }}
          tick={{ fill: INK_SECONDARY, fontSize: 12 }}
          label={{
            value: axisLabel,
            position: 'insideBottom',
            offset: -14,
            fill: INK_MUTED,
            fontSize: 12,
          }}
        />
        <YAxis
          width={44}
          allowDecimals={false}
          tickLine={false}
          axisLine={false}
          tick={{ fill: INK_SECONDARY, fontSize: 12 }}
          label={{
            value: measure,
            angle: -90,
            position: 'insideLeft',
            offset: 14,
            fill: INK_MUTED,
            fontSize: 12,
          }}
        />
        <Tooltip
          cursor={{ fill: HOVER }}
          content={(props) => (
            <WeekTooltip {...props} createdLabel={createdLabel} resolvedLabel={resolvedLabel} />
          )}
        />
        <Bar
          dataKey="created"
          name={createdLabel}
          fill={slotColor(0)}
          stroke={SURFACE}
          strokeWidth={2}
          radius={[4, 4, 0, 0]}
          maxBarSize={24}
          isAnimationActive={false}
        />
        <Bar
          dataKey="resolved"
          name={resolvedLabel}
          fill={slotColor(1)}
          stroke={SURFACE}
          strokeWidth={2}
          radius={[4, 4, 0, 0]}
          maxBarSize={24}
          isAnimationActive={false}
        />
      </BarChart>
    </ResponsiveContainer>
  );
}

/** The tooltip of a week: the tickets created and resolved in it, both at once. */
function WeekTooltip({
  active,
  payload,
  createdLabel,
  resolvedLabel,
}: TooltipContentProps & { createdLabel: string; resolvedLabel: string }) {
  const t = useT();
  const { locale } = useI18n();
  const row = payload?.[0]?.payload as WeekRow | undefined;
  if (!active || !row) {
    return null;
  }
  const lines: TooltipLine[] = [
    { name: createdLabel, color: slotColor(0), value: formatCount(row.created, locale) },
    { name: resolvedLabel, color: slotColor(1), value: formatCount(row.resolved, locale) },
  ];
  return (
    <ChartTooltipBox
      heading={t('dashboard.chart.weekOf', { day: formatDay(row.key, locale) })}
      lines={lines}
    />
  );
}
