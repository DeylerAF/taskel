import type { DayRange } from '@/lib/reports/range';

// What the figures of the dashboard cover: the range, whether it can be asked for, and the three filters (docs/milestones/M4-
// dashboard.md, App). Each section reads the part of it that its reports take: the summary the range and the three filters, the
// time the three filters too, the tasks the project, and the tickets the client.

/** The scope of the figures: `enabled` is false while the range is incomplete or invalid, and then nothing is asked. */
export type DashboardScope = {
  range: DayRange;
  enabled: boolean;
  project: string | null;
  client: string | null;
  person: string | null;
};
