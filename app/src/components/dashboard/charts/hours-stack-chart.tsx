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
import { formatDay, formatDuration } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { niceAxis } from '@/lib/reports/axis';
import { formatHoursNumber, hoursOf } from '@/lib/reports/format';
import { AXIS, GRID, HOVER, INK_MUTED, INK_SECONDARY, SURFACE } from '@/lib/reports/palette';
import type { StackData } from '@/lib/reports/series';
import { ChartTooltipBox, type TooltipLine } from './chart-parts';

/**
 * Hours per day, stacked by project (docs/milestones/M4-dashboard.md, App). Every coloured project is its own series with its
 * colour slot, and the other projects are one grey series (docs/milestones/M6-assistant.md, item 9). A 2px ring of the surface
 * colour separates the touching segments. The day total is the server's, shown in the tooltip.
 */
export function HoursStackChart({ data, height }: { data: StackData; height: number }) {
  const t = useT();
  const { locale } = useI18n();
  const axis = niceAxis(Math.max(0, ...data.rows.map((row) => hoursOf(Number(row.total)))));

  return (
    <ResponsiveContainer width="100%" height={height}>
      <BarChart
        data={data.rows}
        margin={{ top: 8, right: 8, bottom: 26, left: 4 }}
        barCategoryGap="18%"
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
            value: t('dashboard.chart.axisDay'),
            position: 'insideBottom',
            offset: -14,
            fill: INK_MUTED,
            fontSize: 12,
          }}
        />
        <YAxis
          width={60}
          domain={[0, axis.max]}
          ticks={axis.ticks}
          tickLine={false}
          axisLine={false}
          tick={{ fill: INK_SECONDARY, fontSize: 12 }}
          tickFormatter={(value: number) => formatHoursNumber(value, locale)}
          label={{
            value: t('dashboard.chart.axisHours'),
            angle: -90,
            position: 'insideLeft',
            offset: 14,
            fill: INK_MUTED,
            fontSize: 12,
          }}
        />
        <Tooltip
          cursor={{ fill: HOVER }}
          content={(props) => <StackTooltip {...props} data={data} />}
        />
        {data.series.map((series) => (
          <Bar
            key={series.dataKey}
            dataKey={series.dataKey}
            name={series.name}
            stackId="hours"
            fill={series.color}
            stroke={SURFACE}
            strokeWidth={2}
            maxBarSize={24}
            isAnimationActive={false}
          />
        ))}
      </BarChart>
    </ResponsiveContainer>
  );
}

/** The tooltip of a day: each project with its hours (one decimal) and its exact minutes, then the server's total of the day. */
function StackTooltip({ active, payload, data }: TooltipContentProps & { data: StackData }) {
  const t = useT();
  const { locale } = useI18n();
  const row = payload?.[0]?.payload as Record<string, number | string> | undefined;
  if (!active || !row) {
    return null;
  }

  const lines: TooltipLine[] = [];
  data.series.forEach((series, index) => {
    const minutes = Number(row[`m${index}`] ?? 0);
    if (minutes > 0) {
      lines.push({
        name: series.name,
        color: series.color,
        value: t('dashboard.hoursValue', { value: formatHoursNumber(hoursOf(minutes), locale) }),
        detail: formatDuration(minutes, t),
      });
    }
  });
  const footer = `${t('dashboard.chart.dayTotal')}: ${t('dashboard.hoursValue', {
    value: formatHoursNumber(hoursOf(Number(row.total ?? 0)), locale),
  })}`;

  return (
    <ChartTooltipBox heading={formatDay(String(row.key), locale)} lines={lines} footer={footer} />
  );
}
