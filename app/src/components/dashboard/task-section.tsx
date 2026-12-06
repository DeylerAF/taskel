'use client';

import Link from 'next/link';
import { useMemo } from 'react';
import { useTaskSheet } from '@/hooks/use-task-sheet';
import { useTaskReport } from '@/hooks/use-reports';
import { formatDay } from '@/lib/format';
import { useI18n, useT } from '@/lib/i18n/i18n-provider';
import { TASK_STATUS_LABEL_KEYS } from '@/lib/labels';
import { formatCount, formatHoursNumber, hoursOf } from '@/lib/reports/format';
import type { RankedRow } from '@/lib/reports/series';
import { ChartCard } from './charts/chart-card';
import { FigureTable } from './charts/chart-parts';
import { RankedChart } from './charts/ranked-chart';
import type { DashboardScope } from './dashboard-scope';
import { TableCard } from './table-card';
import { viewOf } from './query-view';
import { SectionHeading } from './section-heading';

/** Rows of the two lists of the task report (`TOP_TASKS`): the server holds the same cut. */
const LIST_ROWS = 20;

/** The link of a task key: it opens the task's side sheet over the dashboard. */
const linkClass = 'font-medium text-primary underline-offset-4 hover:underline';

/**
 * The tasks of the range (docs/milestones/M4-dashboard.md, App): the tasks by status, and the two lists of the task report, the
 * overdue tasks and the tasks over their estimate. Statuses are the current ones; the lists take the range and the project.
 */
export function TaskSection({ scope }: { scope: DashboardScope }) {
  const t = useT();
  const { locale } = useI18n();
  const sheet = useTaskSheet();
  const view = viewOf(
    useTaskReport(
      { from: scope.range.from, to: scope.range.to, project: scope.project ?? undefined },
      scope.enabled,
    ),
    t,
  );
  const report = view.data;

  const statusRows: RankedRow[] = useMemo(
    () =>
      report
        ? report.by_status.map((item) => ({
            key: item.status,
            label: t(TASK_STATUS_LABEL_KEYS[item.status]),
            value: item.count,
          }))
        : [],
    [report, t],
  );
  const statusEmpty = report !== undefined && report.by_status.every((item) => item.count === 0);
  const height = Math.max(180, 56 + statusRows.length * 36);

  return (
    <section aria-labelledby="dashboard-tasks-title" className="flex flex-col gap-4">
      <SectionHeading
        id="dashboard-tasks-title"
        title={t('dashboard.tasks.title')}
        note={t('dashboard.tasks.note')}
      />
      <div className="grid gap-4 lg:grid-cols-3">
        <ChartCard
          title={t('dashboard.chart.tasksTitle')}
          description={t('dashboard.chart.tasksDescription')}
          summary={
            report
              ? t('dashboard.chart.summaryTasks', {
                  list: statusRows
                    .map((row) => `${row.label} ${formatCount(row.value, locale)}`)
                    .join('; '),
                })
              : ''
          }
          empty={statusEmpty}
          loading={view.loading}
          error={view.error}
          dimmed={view.dimmed}
          height={height}
          chart={
            <RankedChart
              rows={statusRows}
              unit="count"
              measure={t('dashboard.chart.axisTasks')}
              height={height}
            />
          }
          table={
            <FigureTable
              caption={t('dashboard.chart.tasksTitle')}
              columns={[
                { header: t('common.status') },
                { header: t('dashboard.table.count'), numeric: true },
              ]}
              rows={statusRows.map((row) => [row.label, formatCount(row.value, locale)])}
            />
          }
        />

        <div className="min-w-0 lg:col-span-2">
          <TableCard
            title={t('dashboard.overdue.title')}
            description={t('dashboard.overdue.description')}
            notice={
              report && report.overdue_total > report.overdue.length
                ? t('dashboard.listShown', {
                    shown: formatCount(report.overdue.length, locale),
                    total: formatCount(report.overdue_total, locale),
                  })
                : null
            }
            loading={view.loading}
            error={view.error}
            empty={report !== undefined && report.overdue.length === 0}
            emptyText={t('dashboard.overdue.empty')}
            dimmed={view.dimmed}
          >
            {report ? (
              <FigureTable
                caption={t('dashboard.overdue.title')}
                columns={[
                  { header: t('common.key') },
                  { header: t('common.title') },
                  { header: t('common.project') },
                  { header: t('common.status') },
                  { header: t('dashboard.table.assignee') },
                  { header: t('dashboard.table.due') },
                  { header: t('dashboard.table.daysOverdue'), numeric: true },
                ]}
                rows={report.overdue.map((task) => [
                  <Link key="key" href={sheet.hrefFor(task.key)} className={linkClass}>
                    {task.key}
                  </Link>,
                  task.title,
                  task.project_key,
                  t(TASK_STATUS_LABEL_KEYS[task.status]),
                  task.assignee_name ?? t('dashboard.unassigned'),
                  formatDay(task.due_date, locale),
                  formatCount(task.days_overdue, locale),
                ])}
              />
            ) : null}
          </TableCard>
        </div>
      </div>

      <TableCard
        title={t('dashboard.overEstimate.title')}
        description={t('dashboard.overEstimate.description')}
        loading={view.loading}
        error={view.error}
        empty={report !== undefined && report.over_estimate.length === 0}
        emptyText={t('dashboard.overEstimate.empty')}
        dimmed={view.dimmed}
      >
        {report ? (
          <FigureTable
            caption={t('dashboard.overEstimate.title')}
            columns={[
              { header: t('common.key') },
              { header: t('common.title') },
              { header: t('common.project') },
              { header: t('dashboard.table.estimate'), numeric: true },
              { header: t('dashboard.table.logged'), numeric: true },
              { header: t('dashboard.table.difference'), numeric: true },
            ]}
            rows={report.over_estimate.slice(0, LIST_ROWS).map((task) => [
              <Link key="key" href={sheet.hrefFor(task.key)} className={linkClass}>
                {task.key}
              </Link>,
              task.title,
              task.project_key,
              formatHoursNumber(hoursOf(task.estimate_minutes), locale),
              formatHoursNumber(hoursOf(task.logged_minutes), locale),
              t('dashboard.hoursValue', {
                value: formatHoursNumber(hoursOf(task.overrun_minutes), locale, true),
              }),
            ])}
          />
        ) : null}
      </TableCard>
    </section>
  );
}
