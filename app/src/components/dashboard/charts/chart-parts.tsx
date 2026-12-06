'use client';

import type { ReactNode } from 'react';
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table';
import { cn } from '@/lib/utils';
import { INK, INK_SECONDARY } from '@/lib/reports/palette';

// The parts that every chart shares: the legend that names the series, the tooltip box, and the table that holds the figures.

/** One entry of a legend: the name of a series and its colour. Identity comes from the name; the colour only repeats it. */
export type LegendItem = {
  name: string;
  color: string;
};

/** The legend of a chart with two or more series: a swatch and the name of each (docs/milestones/M4-dashboard.md, App). */
export function ChartLegend({ items, label }: { items: LegendItem[]; label: string }) {
  return (
    <ul
      aria-label={label}
      className="flex flex-wrap gap-x-4 gap-y-1.5 text-xs"
      style={{ color: INK_SECONDARY }}
    >
      {items.map((item) => (
        <li key={item.name} className="flex min-w-0 items-center gap-1.5">
          <span
            aria-hidden="true"
            className="inline-block size-2.5 shrink-0 rounded-[2px]"
            style={{ backgroundColor: item.color }}
          />
          <span className="min-w-0 break-words">{item.name}</span>
        </li>
      ))}
    </ul>
  );
}

/** One line of a tooltip: a series, its value (the value leads) and the exact figure behind it. */
export type TooltipLine = {
  name: string;
  color: string;
  value: string;
  detail?: string;
};

/** The box a tooltip shows: the heading, every series at the hovered place, and an optional line of the server's total. */
export function ChartTooltipBox({
  heading,
  lines,
  footer,
}: {
  heading: string;
  lines: TooltipLine[];
  footer?: string;
}) {
  return (
    <div className="min-w-44 rounded-lg bg-popover px-3 py-2 text-xs text-popover-foreground shadow-md ring-1 ring-foreground/10">
      <p className="mb-1.5 font-medium">{heading}</p>
      <ul className="flex flex-col gap-1">
        {lines.map((line, index) => (
          <li key={`${line.name}-${index}`} className="flex items-start justify-between gap-4">
            <span className="flex min-w-0 items-center gap-1.5" style={{ color: INK_SECONDARY }}>
              <span
                aria-hidden="true"
                className="inline-block h-0.5 w-2.5 shrink-0 rounded-full"
                style={{ backgroundColor: line.color }}
              />
              <span className="min-w-0 break-words">{line.name}</span>
            </span>
            <span className="flex shrink-0 flex-col items-end">
              <span className="font-semibold" style={{ color: INK }}>
                {line.value}
              </span>
              {line.detail ? <span style={{ color: INK_SECONDARY }}>{line.detail}</span> : null}
            </span>
          </li>
        ))}
      </ul>
      {footer ? (
        <p className="mt-1.5 border-t border-border pt-1.5" style={{ color: INK_SECONDARY }}>
          {footer}
        </p>
      ) : null}
    </div>
  );
}

/**
 * A table of figures: the twin of a chart. A column whose figures are numbers is right-aligned, so the digits line up.
 * `caption` names the table for a screen reader; the chart's title says the same.
 */
export function FigureTable({
  caption,
  columns,
  rows,
}: {
  caption: string;
  columns: Array<{ header: string; numeric?: boolean }>;
  rows: ReactNode[][];
}) {
  return (
    <Table>
      <caption className="sr-only">{caption}</caption>
      <TableHeader>
        <TableRow>
          {columns.map((column, index) => (
            <TableHead
              key={`${column.header}-${index}`}
              className={cn(column.numeric && 'text-right')}
            >
              {column.header}
            </TableHead>
          ))}
        </TableRow>
      </TableHeader>
      <TableBody>
        {rows.map((cells, rowIndex) => (
          <TableRow key={rowIndex}>
            {cells.map((cell, index) => (
              <TableCell
                key={index}
                className={cn(columns[index]?.numeric && 'text-right tabular-nums')}
              >
                {cell}
              </TableCell>
            ))}
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}
