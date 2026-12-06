'use client';

import { useMemo } from 'react';
import { useReportSummary, useTicketReport } from '@/hooks/use-reports';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { formatCount } from '@/lib/reports/format';
import { slotColor } from '@/lib/reports/palette';
import { weekRows } from '@/lib/reports/series';
import { ChartCard } from './charts/chart-card';
import { ChartLegend, FigureTable, type LegendItem } from './charts/chart-parts';
import { WeeksChart } from './charts/weeks-chart';
import type { DashboardScope } from './dashboard-scope';
import { viewOf } from './query-view';
import { SectionHeading } from './section-heading';

/** The height of the weekly chart's picture. */
const WEEKS_HEIGHT = 300;

/**
 * The tickets of the range (docs/milestones/M4-dashboard.md, App): created against resolved, per week, and the totals of the range
 * from the summary. The client filter scopes them; a personal token sees no ticket of a client without AI consent (the server).
 */
export function TicketSection({ scope }: { scope: DashboardScope }) {
  const t = useT();
  const { locale } = useI18n();
  const view = viewOf(
    useTicketReport(
      { from: scope.range.from, to: scope.range.to, client_id: scope.client ?? undefined },
      scope.enabled,
    ),
    t,
  );
  // The totals come from the summary with the filter the bars use (the client), so the figures beside them describe the same tickets.
  // The chart is one figure with its text summary, so it waits for the totals as well and shows their failure with its own.
  const totalsView = viewOf(
    useReportSummary(
      { from: scope.range.from, to: scope.range.to, client_id: scope.client ?? undefined },
      scope.enabled,
    ),
    t,
  );
  const totals = totalsView.data?.tickets;
  const rows = useMemo(
    () => (view.data ? weekRows(view.data.per_week, locale) : []),
    [view.data, locale],
  );
  const empty =
    view.data !== undefined && rows.every((row) => row.created === 0 && row.resolved === 0);
  const legend: LegendItem[] = [
    { name: t('dashboard.chart.created'), color: slotColor(0) },
    { name: t('dashboard.chart.resolved'), color: slotColor(1) },
  ];

  return (
    <section aria-labelledby="dashboard-tickets-title" className="flex flex-col gap-4">
      <SectionHeading
        id="dashboard-tickets-title"
        title={t('dashboard.tickets.title')}
        note={t('dashboard.tickets.note')}
      />
      <ChartCard
        title={t('dashboard.chart.ticketsTitle')}
        description={t('dashboard.chart.ticketsDescription')}
        summary={
          totals
            ? t('dashboard.chart.summaryTickets', {
                created: formatCount(totals.created, locale),
                resolved: formatCount(totals.resolved, locale),
              })
            : ''
        }
        empty={empty}
        loading={view.loading || totalsView.loading}
        error={view.error ?? totalsView.error}
        dimmed={view.dimmed || totalsView.dimmed}
        height={WEEKS_HEIGHT}
        chart={
          <WeeksChart
            rows={rows}
            height={WEEKS_HEIGHT}
            createdLabel={t('dashboard.chart.created')}
            resolvedLabel={t('dashboard.chart.resolved')}
            axisLabel={t('dashboard.chart.axisWeek')}
            measure={t('dashboard.chart.axisTickets')}
          />
        }
        legend={<ChartLegend items={legend} label={t('dashboard.chart.ticketsTitle')} />}
        table={
          <FigureTable
            caption={t('dashboard.chart.ticketsTitle')}
            columns={[
              { header: t('dashboard.table.week') },
              { header: t('dashboard.chart.created'), numeric: true },
              { header: t('dashboard.chart.resolved'), numeric: true },
            ]}
            rows={rows.map((row) => [
              row.label,
              formatCount(row.created, locale),
              formatCount(row.resolved, locale),
            ])}
          />
        }
      />
    </section>
  );
}
