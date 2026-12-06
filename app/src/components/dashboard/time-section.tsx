'use client';

import { Download } from 'lucide-react';
import { useMemo } from 'react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { useExportTimeCsv, useTimeReport } from '@/hooks/use-reports';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { announceSaved, saveBlob } from '@/lib/download';
import { formatDay } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { formatCount, formatHoursNumber, hoursOf } from '@/lib/reports/format';
import { slotsByHours } from '@/lib/reports/palette';
import { buildStack, rankedFromTime, type RankedRow, type StackSeries } from '@/lib/reports/series';
import type { TimeReportDto, TimeReportRow, TimeTotals } from '@/types/api';
import { ChartCard } from './charts/chart-card';
import { ChartLegend, FigureTable, type LegendItem } from './charts/chart-parts';
import { HoursStackChart } from './charts/hours-stack-chart';
import { RankedChart } from './charts/ranked-chart';
import type { DashboardScope } from './dashboard-scope';
import { type QueryView, viewOf } from './query-view';
import { SectionHeading } from './section-heading';

/** The bars of a ranked chart: the largest ones. The table holds every row. */
const CHART_BARS = 12;
/** The height of the stacked chart's picture. */
const STACK_HEIGHT = 300;

/** The height of a ranked chart: a row per bar, and room for its axis. */
function barsHeight(rows: number): number {
  return Math.max(160, 56 + rows * 36);
}

/** The legend of a stacked chart: one entry per series, the coloured projects by their names and the other projects in grey. */
function legendOf(series: StackSeries[]): LegendItem[] {
  return series.map((item) => ({ name: item.name, color: item.color }));
}

/** A row of the billable chart: one kind of entry, with the server's totals of it. */
function billableRow(label: string, key: string, totals: TimeTotals): RankedRow {
  return {
    key,
    label,
    value: hoursOf(totals.minutes),
    minutes: totals.minutes,
    entries: totals.entries,
  };
}

/**
 * The time of the range (docs/milestones/M4-dashboard.md, App): hours per day stacked by project, hours by project, hours by
 * person, billable against non-billable, and the CSV of the entries. Every figure is the server's; the page converts minutes to
 * hours and shapes the rows into series. The colours go to the eight projects with the most hours in the range, and the other
 * projects are drawn together as one series (`slotsByHours`, docs/milestones/M6-assistant.md, item 9).
 */
export function TimeSection({ scope }: { scope: DashboardScope }) {
  const t = useT();
  const { locale } = useI18n();
  const { from, to } = scope.range;
  const filters = {
    from,
    to,
    project: scope.project ?? undefined,
    client_id: scope.client ?? undefined,
    user_id: scope.person ?? undefined,
  };
  const enabled = scope.enabled;

  const days = viewOf(useTimeReport({ ...filters, group_by: 'day' }, enabled), t);
  const split = viewOf(
    useTimeReport({ ...filters, group_by: 'day', split_by: 'project' }, enabled),
    t,
  );
  const byProject = viewOf(useTimeReport({ ...filters, group_by: 'project' }, enabled), t);
  const byPerson = viewOf(useTimeReport({ ...filters, group_by: 'user' }, enabled), t);
  const billable = viewOf(
    useTimeReport({ ...filters, group_by: 'project', billable: true }, enabled),
    t,
  );
  const notBillable = viewOf(
    useTimeReport({ ...filters, group_by: 'project', billable: false }, enabled),
    t,
  );
  const csv = useExportTimeCsv();

  // The colours belong to this view: the eight projects with the most hours in the range take them, from the same answer as
  // the ranked project chart, so the two agree.
  const slots = useMemo(() => slotsByHours(byProject.data?.rows ?? []), [byProject.data]);
  const otherName = t('dashboard.chart.otherProjects');
  const stack = useMemo(
    () =>
      days.data && split.data && byProject.data
        ? buildStack(days.data.rows, split.data.rows, slots, locale, otherName)
        : null,
    [days.data, split.data, byProject.data, slots, locale, otherName],
  );

  const hoursText = (minutes: number) =>
    t('dashboard.hoursValue', { value: formatHoursNumber(hoursOf(minutes), locale) });

  function downloadCsv() {
    csv.mutate(
      {
        from,
        to,
        project: scope.project ?? undefined,
        client_id: scope.client ?? undefined,
        user_id: scope.person ?? undefined,
        // Excel in Spanish locales splits columns on the semicolon (docs/milestones/M4-dashboard.md, Rules).
        separator: locale === 'es' ? 'semicolon' : 'comma',
      },
      {
        onSuccess: (blob) =>
          saveBlob(blob, `time-report-${from}-${to}.csv`)
            .then((outcome) => announceSaved(outcome, t))
            .catch(() => toast.error(t('desktop.save.failed'))),
        onError: (error) =>
          toast.error(t(errorMessageKeyWith(error, { validation: 'dashboard.exportTooLarge' }))),
      },
    );
  }

  const stackSeries = stack?.series ?? [];
  const stackLegend = legendOf(stackSeries);
  const projectRows = byProject.data
    ? rankedFromTime(byProject.data.rows, (row: TimeReportRow) => `${row.key} · ${row.label}`)
    : [];
  const personRows = byPerson.data
    ? rankedFromTime(byPerson.data.rows, (row: TimeReportRow) => row.label)
    : [];
  const billableRows: RankedRow[] =
    billable.data && notBillable.data
      ? [
          billableRow(t('dashboard.chart.billable'), 'billable', billable.data.totals),
          billableRow(t('dashboard.chart.notBillable'), 'not-billable', notBillable.data.totals),
        ]
      : [];

  return (
    <section aria-labelledby="dashboard-time-title" className="flex flex-col gap-4">
      <SectionHeading
        id="dashboard-time-title"
        title={t('dashboard.time.title')}
        note={t('dashboard.time.note')}
        actions={
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={!enabled || csv.isPending}
            onClick={downloadCsv}
          >
            <Download aria-hidden="true" />
            {csv.isPending ? t('dashboard.exporting') : t('dashboard.exportCsv')}
          </Button>
        }
      />

      <ChartCard
        title={t('dashboard.chart.stackedTitle')}
        description={t('dashboard.chart.stackedDescription')}
        summary={
          stack && days.data
            ? t('dashboard.chart.summaryStacked', {
                total: hoursText(days.data.totals.minutes),
                days: formatCount(stack.rows.length, locale),
                projects: formatCount(stack.projects, locale),
              })
            : ''
        }
        empty={days.data !== undefined && days.data.totals.minutes === 0}
        notice={split.data?.truncated ? t('dashboard.chart.truncated') : null}
        loading={days.loading || split.loading || byProject.loading}
        error={days.error ?? split.error}
        dimmed={days.dimmed || split.dimmed}
        height={STACK_HEIGHT}
        chart={stack ? <HoursStackChart data={stack} height={STACK_HEIGHT} /> : null}
        legend={
          stackSeries.length >= 2 || stackSeries.some((item) => item.other) ? (
            <ChartLegend items={stackLegend} label={t('dashboard.chart.stackedTitle')} />
          ) : null
        }
        table={
          stack ? (
            <FigureTable
              caption={t('dashboard.chart.stackedTitle')}
              columns={[
                { header: t('dashboard.chart.axisDay') },
                ...stackSeries.map((series) => ({ header: series.name, numeric: true })),
                { header: t('dashboard.table.total'), numeric: true },
              ]}
              rows={stack.rows.map((row) => [
                formatDay(String(row.key), locale),
                ...stackSeries.map((_, index) =>
                  formatHoursNumber(Number(row[`s${index}`]), locale),
                ),
                formatHoursNumber(hoursOf(Number(row.total)), locale),
              ])}
            />
          ) : null
        }
      />

      <div className="grid gap-4 lg:grid-cols-2">
        <RankedTimeCard
          title={t('dashboard.chart.projectTitle')}
          description={t('dashboard.chart.projectDescription')}
          nameHeader={t('common.project')}
          summaryKey="dashboard.chart.summaryProjects"
          rows={projectRows}
          view={byProject}
        />
        <RankedTimeCard
          title={t('dashboard.chart.personTitle')}
          description={t('dashboard.chart.personDescription')}
          nameHeader={t('dashboard.personLabel')}
          summaryKey="dashboard.chart.summaryPeople"
          rows={personRows}
          view={byPerson}
        />
      </div>

      <ChartCard
        title={t('dashboard.chart.billableTitle')}
        description={t('dashboard.chart.billableDescription')}
        summary={
          billable.data && notBillable.data
            ? t('dashboard.chart.summaryBillable', {
                billable: hoursText(billable.data.totals.minutes),
                notBillable: hoursText(notBillable.data.totals.minutes),
              })
            : ''
        }
        empty={
          billable.data !== undefined &&
          notBillable.data !== undefined &&
          billable.data.totals.minutes === 0 &&
          notBillable.data.totals.minutes === 0
        }
        loading={billable.loading || notBillable.loading}
        error={billable.error ?? notBillable.error}
        dimmed={billable.dimmed || notBillable.dimmed}
        height={barsHeight(2)}
        chart={
          <RankedChart
            rows={billableRows}
            unit="hours"
            measure={t('dashboard.chart.axisHours')}
            height={barsHeight(2)}
          />
        }
        table={
          <FigureTable
            caption={t('dashboard.chart.billableTitle')}
            columns={[
              { header: t('common.type') },
              { header: t('dashboard.table.hours'), numeric: true },
              { header: t('dashboard.table.minutes'), numeric: true },
              { header: t('dashboard.table.entries'), numeric: true },
            ]}
            rows={billableRows.map((row) => [
              row.label,
              formatHoursNumber(row.value, locale),
              formatCount(row.minutes ?? 0, locale),
              formatCount(row.entries ?? 0, locale),
            ])}
          />
        }
      />
    </section>
  );
}

/**
 * A ranked chart of the time with its table: the largest rows are drawn, the table holds them all, and the summary names the
 * total and the largest row, both from the server's answer.
 */
function RankedTimeCard({
  title,
  description,
  nameHeader,
  summaryKey,
  rows,
  view,
}: {
  title: string;
  description: string;
  nameHeader: string;
  summaryKey: 'dashboard.chart.summaryProjects' | 'dashboard.chart.summaryPeople';
  rows: RankedRow[];
  view: QueryView<TimeReportDto>;
}) {
  const t = useT();
  const { locale } = useI18n();
  const minutes = view.data?.totals.minutes;
  const shown = rows.slice(0, CHART_BARS);
  const truncated = view.data?.truncated === true;
  const notice = truncated
    ? t('dashboard.chart.truncated')
    : rows.length > CHART_BARS
      ? t('dashboard.chart.topOnly', {
          shown: formatCount(CHART_BARS, locale),
          total: formatCount(rows.length, locale),
        })
      : null;
  const top = rows[0];
  const summary =
    top && minutes !== undefined
      ? t(summaryKey, {
          total: t('dashboard.hoursValue', { value: formatHoursNumber(hoursOf(minutes), locale) }),
          top: top.label,
          topValue: t('dashboard.hoursValue', { value: formatHoursNumber(top.value, locale) }),
        })
      : '';

  return (
    <ChartCard
      title={title}
      description={description}
      summary={summary}
      empty={view.data !== undefined && minutes === 0}
      notice={notice}
      loading={view.loading}
      error={view.error}
      dimmed={view.dimmed}
      height={barsHeight(shown.length)}
      chart={
        <RankedChart
          rows={shown}
          unit="hours"
          measure={t('dashboard.chart.axisHours')}
          height={barsHeight(shown.length)}
        />
      }
      table={
        <FigureTable
          caption={title}
          columns={[
            { header: nameHeader },
            { header: t('dashboard.table.hours'), numeric: true },
            { header: t('dashboard.table.minutes'), numeric: true },
            { header: t('dashboard.table.entries'), numeric: true },
          ]}
          rows={rows.map((row) => [
            row.label,
            formatHoursNumber(row.value, locale),
            formatCount(row.minutes ?? 0, locale),
            formatCount(row.entries ?? 0, locale),
          ])}
        />
      }
    />
  );
}
