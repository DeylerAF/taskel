'use client';

import type { ReactNode } from 'react';
import { Card, CardContent } from '@/components/ui/card';
import { Skeleton } from '@/components/ui/skeleton';
import { useReportSummary } from '@/hooks/use-reports';
import type { SummaryFilters } from '@/lib/api/reports';
import { formatDay } from '@/lib/format';
import { countKey, type Translate, useI18n, useT } from '@/lib/i18n/i18n-provider';
import type { Locale } from '@/lib/i18n/locales';
import { STAFF_TICKET_STATUS_LABEL_KEYS } from '@/lib/labels';
import { formatCount, formatHoursNumber, formatResponseTime, hoursOf } from '@/lib/reports/format';
import { INK_SECONDARY } from '@/lib/reports/palette';
import type { ResponseStats } from '@/types/api';
import { cn } from '@/lib/utils';
import type { DashboardScope } from './dashboard-scope';
import { SectionHeading } from './section-heading';
import { viewOf } from './query-view';

/**
 * The headline figures (`GET /reports/summary`), in three groups: time, tasks and tickets. They cover the range and follow the
 * project, client and person filters; the caller's own figures and the current ones are named in the section's note.
 */
export function KpiSection({
  scope,
  team,
}: {
  scope: DashboardScope;
  /** False for a person who reads only their own time: the figures of the team's time are left out. */
  team: boolean;
}) {
  const t = useT();
  const { locale } = useI18n();
  const view = viewOf(useReportSummary(summaryFilters(scope), scope.enabled), t);
  const summary = view.data;
  // Until the figures come, a tile shows a placeholder; after a failure, a dash.
  const placeholder = view.error === null ? undefined : '–';
  const hours = (minutes: number) =>
    t('dashboard.hoursValue', { value: formatHoursNumber(hoursOf(minutes), locale) });
  const count = (value: number) => formatCount(value, locale);

  return (
    <section aria-labelledby="dashboard-kpi-title" className="flex flex-col gap-4">
      <SectionHeading
        id="dashboard-kpi-title"
        title={t('dashboard.kpi.title')}
        note={t('dashboard.kpi.note')}
      />
      {view.error !== null ? (
        <p role="alert" className="text-sm text-destructive">
          {view.error}
        </p>
      ) : null}

      <KpiGroup title={t('dashboard.kpi.groupTime')} columns="xl:grid-cols-5" dimmed={view.dimmed}>
        <StatTile
          label={t('dashboard.kpi.myToday')}
          value={summary ? hours(summary.my_minutes_today) : placeholder}
          helper={
            summary
              ? t('dashboard.kpi.todayOf', { day: formatDay(summary.today, locale) })
              : undefined
          }
        />
        <StatTile
          label={t('dashboard.kpi.myWeek')}
          value={summary ? hours(summary.my_minutes_this_week) : placeholder}
          helper={
            summary
              ? t('dashboard.rangeText', {
                  from: formatDay(summary.week_from, locale),
                  to: formatDay(summary.week_to, locale),
                })
              : undefined
          }
        />
        {team ? (
          <>
            <StatTile
              label={t('dashboard.kpi.teamHours')}
              value={summary ? hours(summary.team_minutes) : placeholder}
            />
            <StatTile
              label={t('dashboard.kpi.billableHours')}
              value={summary ? hours(summary.billable_minutes) : placeholder}
            />
            <StatTile
              label={t('dashboard.kpi.peopleWithTime')}
              value={summary ? count(summary.people_with_time) : placeholder}
            />
          </>
        ) : null}
      </KpiGroup>

      <KpiGroup title={t('dashboard.kpi.groupTasks')} columns="xl:grid-cols-3" dimmed={view.dimmed}>
        <StatTile
          label={t('dashboard.kpi.openTasks')}
          value={summary ? count(summary.tasks.open_all) : placeholder}
          helper={
            summary ? t('dashboard.kpi.mine', { count: count(summary.tasks.open_mine) }) : undefined
          }
        />
        <StatTile
          label={t('dashboard.kpi.overdueTasks')}
          value={summary ? count(summary.tasks.overdue_all) : placeholder}
          helper={
            summary
              ? t('dashboard.kpi.mine', { count: count(summary.tasks.overdue_mine) })
              : undefined
          }
        />
        <StatTile
          label={t('dashboard.kpi.completedTasks')}
          value={summary ? count(summary.tasks.completed_all) : placeholder}
          helper={
            summary
              ? t('dashboard.kpi.mine', { count: count(summary.tasks.completed_mine) })
              : undefined
          }
        />
      </KpiGroup>

      <KpiGroup
        title={t('dashboard.kpi.groupTickets')}
        columns="xl:grid-cols-3"
        dimmed={view.dimmed}
      >
        <StatTile
          label={t('dashboard.kpi.ticketsCreated')}
          value={summary ? count(summary.tickets.created) : placeholder}
        />
        <StatTile
          label={t('dashboard.kpi.ticketsResolved')}
          value={summary ? count(summary.tickets.resolved) : placeholder}
        />
        <Card size="sm">
          <CardContent className="flex flex-col gap-2">
            <p className="text-sm text-muted-foreground">{t('dashboard.kpi.ticketsOpen')}</p>
            {summary ? (
              <dl className="grid grid-cols-2 gap-x-4 gap-y-1 text-sm">
                {summary.tickets.open_by_status.map((item) => (
                  <div key={item.status} className="flex items-baseline justify-between gap-2">
                    <dt style={{ color: INK_SECONDARY }}>
                      {t(STAFF_TICKET_STATUS_LABEL_KEYS[item.status])}
                    </dt>
                    <dd className="font-semibold">{count(item.count)}</dd>
                  </div>
                ))}
              </dl>
            ) : (
              <Skeleton className="h-16 w-full" />
            )}
          </CardContent>
        </Card>
        <StatTile
          label={t('dashboard.kpi.unread')}
          value={summary ? count(summary.tickets.unread_for_me) : placeholder}
        />
        <StatTile
          label={t('dashboard.kpi.firstResponse')}
          value={
            summary
              ? formatResponseTime(summary.tickets.first_response.median_minutes, t)
              : placeholder
          }
          helper={summary ? responseHelper(summary.tickets.first_response, t, locale) : undefined}
        />
        <StatTile
          label={t('dashboard.kpi.resolution')}
          value={
            summary ? formatResponseTime(summary.tickets.resolution.median_minutes, t) : placeholder
          }
          helper={summary ? responseHelper(summary.tickets.resolution, t, locale) : undefined}
        />
      </KpiGroup>
    </section>
  );
}

/** A group of tiles under its own heading; the group fades while earlier figures are on screen. */
function KpiGroup({
  title,
  columns,
  dimmed,
  children,
}: {
  title: string;
  /** The columns of the group from the wide breakpoint: a group of five tiles fills one row, and so on. */
  columns: 'xl:grid-cols-3' | 'xl:grid-cols-5';
  dimmed: boolean;
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-2">
      <h3 className="text-sm font-medium text-muted-foreground">{title}</h3>
      <div
        className={cn(
          'grid gap-3 transition-opacity sm:grid-cols-2',
          columns,
          dimmed && 'opacity-60',
        )}
      >
        {children}
      </div>
    </div>
  );
}

/** One figure: its label in sentence case, its value, and a line of what it rests on. A missing value is a placeholder. */
function StatTile({
  label,
  value,
  helper,
}: {
  label: string;
  value: string | undefined;
  helper?: string;
}) {
  return (
    <Card size="sm">
      <CardContent className="flex flex-col gap-1">
        <p className="text-sm text-muted-foreground">{label}</p>
        {value === undefined ? (
          <Skeleton className="h-8 w-24" />
        ) : (
          <p className="text-2xl font-semibold">{value}</p>
        )}
        {helper ? (
          <p className="text-xs" style={{ color: INK_SECONDARY }}>
            {helper}
          </p>
        ) : null}
      </CardContent>
    </Card>
  );
}

/** The query of the headline figures: the range and each filter the scope sets (`undefined` leaves a filter out). */
function summaryFilters(scope: DashboardScope): SummaryFilters {
  return {
    from: scope.range.from,
    to: scope.range.to,
    project: scope.project ?? undefined,
    client_id: scope.client ?? undefined,
    user_id: scope.person ?? undefined,
  };
}

/** The percentile and the number of tickets a response time rests on, in the singular for one ticket (`countKey`). */
function responseHelper(stats: ResponseStats, t: Translate, locale: Locale): string {
  const percentile = t('dashboard.kpi.p90', { value: formatResponseTime(stats.p90_minutes, t) });
  const basis = t(countKey('dashboard.kpi.basedOn', stats.count, locale), {
    count: formatCount(stats.count, locale),
  });
  return `${percentile} · ${basis}`;
}
