'use client';

import {
  Bar,
  BarChart,
  CartesianGrid,
  LabelList,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
  type TooltipContentProps,
} from 'recharts';
import { formatDuration } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { niceAxis } from '@/lib/reports/axis';
import { formatCount, formatHoursNumber } from '@/lib/reports/format';
import { AXIS, GRID, HOVER, INK, INK_MUTED, INK_SECONDARY, slotColor } from '@/lib/reports/palette';
import type { RankedRow } from '@/lib/reports/series';
import { ChartTooltipBox } from './chart-parts';

/** The category names a bar chart shows in full up to this many characters; longer ones end in an ellipsis (the full name stays in the title). */
const NAME_CHARS = 30;
/** The widest room of the category names, in pixels: a name longer than this is cut. */
const NAME_WIDTH = 200;
/** The narrowest room of the category names, in pixels, so that a short name keeps the plot wide. */
const MIN_NAME_WIDTH = 96;

/** The room of the category names: the longest name shown, at about seven pixels a character, between the two widths. */
function nameColumnWidth(rows: RankedRow[]): number {
  const longest = rows.reduce(
    (most, row) => Math.max(most, Math.min(row.label.length, NAME_CHARS)),
    0,
  );
  return Math.min(NAME_WIDTH, Math.max(MIN_NAME_WIDTH, longest * 7 + 16));
}

/** One category name, cut to fit, with the full name as its title. Text is never a series colour. */
function CategoryTick({
  x = 0,
  y = 0,
  payload,
}: {
  x?: number;
  y?: number;
  payload?: { value?: string };
}) {
  const full = payload?.value ?? '';
  const shown = full.length > NAME_CHARS ? `${full.slice(0, NAME_CHARS - 1)}…` : full;
  return (
    <text x={x} y={y} dy={4} dx={-8} textAnchor="end" fontSize={12} style={{ fill: INK }}>
      <title>{full}</title>
      {shown}
    </text>
  );
}

/**
 * Bars laid out in rows, one per category, largest first when the server sorted them so (docs/milestones/M4-dashboard.md, App).
 * One hue, because the categories are not series of their own: the bar length carries the value, and the value sits at the tip.
 */
export function RankedChart({
  rows,
  unit,
  measure,
  height,
}: {
  rows: RankedRow[];
  unit: 'hours' | 'count';
  /** What the bars measure, such as `Hours`: the axis title and the tooltip name. */
  measure: string;
  height: number;
}) {
  const t = useT();
  const { locale } = useI18n();
  const axis = unit === 'hours' ? niceAxis(Math.max(0, ...rows.map((row) => row.value))) : null;
  const nameWidth = nameColumnWidth(rows);
  const format = (value: number) =>
    unit === 'hours'
      ? t('dashboard.hoursValue', { value: formatHoursNumber(value, locale) })
      : formatCount(value, locale);

  return (
    <ResponsiveContainer width="100%" height={height}>
      <BarChart
        data={rows}
        layout="vertical"
        margin={{ top: 4, right: 64, bottom: 26, left: 4 }}
        barCategoryGap="24%"
      >
        <CartesianGrid horizontal={false} stroke={GRID} />
        <XAxis
          type="number"
          domain={axis ? [0, axis.max] : undefined}
          ticks={axis?.ticks}
          allowDecimals={unit === 'hours'}
          tickLine={false}
          axisLine={{ stroke: AXIS }}
          tick={{ fill: INK_SECONDARY, fontSize: 12 }}
          tickFormatter={(value: number) =>
            unit === 'hours' ? formatHoursNumber(value, locale) : formatCount(value, locale)
          }
          label={{
            value: measure,
            position: 'insideBottom',
            offset: -14,
            fill: INK_MUTED,
            fontSize: 12,
          }}
        />
        <YAxis
          type="category"
          dataKey="label"
          width={nameWidth}
          interval={0}
          tickLine={false}
          axisLine={{ stroke: AXIS }}
          tick={<CategoryTick />}
        />
        <Tooltip
          cursor={{ fill: HOVER }}
          content={(props) => <RankedTooltip {...props} unit={unit} measure={measure} />}
        />
        <Bar
          dataKey="value"
          name={measure}
          fill={slotColor(0)}
          radius={[0, 4, 4, 0]}
          maxBarSize={24}
          isAnimationActive={false}
        >
          <LabelList
            dataKey="value"
            position="right"
            formatter={(value: unknown) => format(Number(value))}
            fill={INK_SECONDARY}
            fontSize={12}
          />
        </Bar>
      </BarChart>
    </ResponsiveContainer>
  );
}

/** The tooltip of a bar: its name, its value, and for hours the exact minutes and the entries behind it. */
function RankedTooltip({
  active,
  payload,
  unit,
  measure,
}: TooltipContentProps & { unit: 'hours' | 'count'; measure: string }) {
  const t = useT();
  const { locale } = useI18n();
  const row = payload?.[0]?.payload as RankedRow | undefined;
  if (!active || !row) {
    return null;
  }
  const value =
    unit === 'hours'
      ? t('dashboard.hoursValue', { value: formatHoursNumber(row.value, locale) })
      : formatCount(row.value, locale);
  const detail =
    unit === 'hours'
      ? `${formatDuration(row.minutes ?? 0, t)} · ${t('dashboard.chart.entries', { count: formatCount(row.entries ?? 0, locale) })}`
      : undefined;

  return (
    <ChartTooltipBox
      heading={row.label}
      lines={[{ name: measure, color: slotColor(0), value, detail }]}
    />
  );
}
