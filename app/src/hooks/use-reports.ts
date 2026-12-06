import { keepPreviousData, useMutation, useQuery } from '@tanstack/react-query';
import { retryWhenUnreachable } from '@/lib/api/query';
import {
  getReportSummary,
  getTaskReport,
  getTicketReport,
  getTimeReport,
  getTimeReportCsv,
  type ReportRange,
  type SummaryFilters,
  type TimeCsvFilters,
  type TimeReportFilters,
} from '@/lib/api/reports';

// TanStack Query hooks of the reports (`['reports', kind, filters]`). A range or a filter that changes keeps the figures of
// the one before on screen until the new ones arrive, so the dashboard never flashes empty (docs/milestones/M4-dashboard.md).
// `enabled` false waits for a range that is complete and valid.

export function useReportSummary(filters: SummaryFilters, enabled = true) {
  return useQuery({
    queryKey: ['reports', 'summary', filters],
    queryFn: () => getReportSummary(filters),
    enabled,
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
  });
}

export function useTimeReport(filters: TimeReportFilters, enabled = true) {
  return useQuery({
    queryKey: ['reports', 'time', filters],
    queryFn: () => getTimeReport(filters),
    enabled,
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
  });
}

export function useTaskReport(filters: ReportRange & { project?: string }, enabled = true) {
  return useQuery({
    queryKey: ['reports', 'tasks', filters],
    queryFn: () => getTaskReport(filters),
    enabled,
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
  });
}

export function useTicketReport(filters: ReportRange & { client_id?: string }, enabled = true) {
  return useQuery({
    queryKey: ['reports', 'tickets', filters],
    queryFn: () => getTicketReport(filters),
    enabled,
    placeholderData: keepPreviousData,
    retry: retryWhenUnreachable,
  });
}

/** The time CSV of a range. It is a file, not a list: nothing is cached, and the caller saves the bytes it returns. */
export function useExportTimeCsv() {
  return useMutation({
    mutationFn: (filters: TimeCsvFilters) => getTimeReportCsv(filters),
  });
}
