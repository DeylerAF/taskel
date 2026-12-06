// Calendar days of the timesheet (docs/milestones/M2-work-and-mcp.md, App: `/time/`). A day is `YYYY-MM-DD`, as the API
// sends it. The arithmetic below works on the calendar date alone, in UTC, so no time zone takes part: the zone of the
// person decides which day is today (`todayIn`), and the server decides which day an entry belongs to (`work_date`).

/** The Monday of the week that holds `day`: the timesheet's weeks run Monday to Sunday. */
export function startOfWeek(day: string): string {
  const weekday = utcDate(day).getUTCDay(); // 0 is Sunday
  return addDays(day, -((weekday + 6) % 7));
}

/** `day` moved by `days` calendar days (negative to go back). */
export function addDays(day: string, days: number): string {
  const moved = utcDate(day);
  moved.setUTCDate(moved.getUTCDate() + days);
  return moved.toISOString().slice(0, 10);
}

/** The seven days of the week that starts on `monday`, in order. */
export function weekDays(monday: string): string[] {
  return Array.from({ length: 7 }, (_, index) => addDays(monday, index));
}

/** The day `YYYY-MM-DD` as a UTC date, so its calendar fields are read without any zone shift. */
function utcDate(day: string): Date {
  const [year, month, date] = day.split('-').map(Number);
  return new Date(Date.UTC(year, month - 1, date));
}
