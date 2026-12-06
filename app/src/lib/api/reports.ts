import type {
  ReportGroup,
  SummaryDto,
  TaskReportDto,
  TicketReportDto,
  TimeReportDto,
} from '@/types/api';
import { api, apiBlob } from './client';
import { queryString } from './query';

// The report endpoints of milestone M4 (docs/milestones/M4-dashboard.md, API). Staff only. A range is inclusive local days
// (`from`, `to`, as `YYYY-MM-DD`). Every figure comes from the server: the page reads them and changes none.

/** A range of days, both ends included. */
export type ReportRange = {
  from: string;
  to: string;
};

/** The filters of `GET /reports/time` and of its CSV. Each one is optional, and they combine. */
export type TimeReportFilters = ReportRange & {
  group_by?: ReportGroup;
  split_by?: ReportGroup;
  project?: string;
  client_id?: string;
  user_id?: string;
  billable?: boolean;
};

/** The filters of `GET /reports/time.csv`: the time filters without the groupings, and the list separator. */
export type TimeCsvFilters = ReportRange & {
  project?: string;
  client_id?: string;
  user_id?: string;
  billable?: boolean;
  separator: 'comma' | 'semicolon';
};

/**
 * The filters of `GET /reports/summary`: a range and the three filters of the time reports. The filters narrow the team, task and
 * ticket figures; the caller's own figures and the unread count do not change with them.
 */
export type SummaryFilters = ReportRange & {
  project?: string;
  client_id?: string;
  user_id?: string;
};

/** The figures of a range for the headline cards (`GET /reports/summary`), narrowed by the filters that are set. */
export function getReportSummary(filters: SummaryFilters): Promise<SummaryDto> {
  return api<SummaryDto>(`/api/v1/reports/summary${queryString(filters)}`);
}

/** The time of a range, grouped and split as the filters say (`GET /reports/time`). */
export function getTimeReport(filters: TimeReportFilters): Promise<TimeReportDto> {
  return api<TimeReportDto>(`/api/v1/reports/time${queryString(filters)}`);
}

/** The time of a range as a CSV file, one row per entry (`GET /reports/time.csv`). The bytes come with the bearer header. */
export function getTimeReportCsv(filters: TimeCsvFilters): Promise<Blob> {
  return apiBlob(`/api/v1/reports/time.csv${queryString(filters)}`, {
    headers: { Accept: 'text/csv' },
  });
}

/** The tasks of a range: the counts by status, the weeks, the overdue and the over-estimate lists (`GET /reports/tasks`). */
export function getTaskReport(filters: ReportRange & { project?: string }): Promise<TaskReportDto> {
  return api<TaskReportDto>(`/api/v1/reports/tasks${queryString(filters)}`);
}

/** The tickets of a range: the counts, the weeks, the response times and the top clients (`GET /reports/tickets`). */
export function getTicketReport(
  filters: ReportRange & { client_id?: string },
): Promise<TicketReportDto> {
  return api<TicketReportDto>(`/api/v1/reports/tickets${queryString(filters)}`);
}
