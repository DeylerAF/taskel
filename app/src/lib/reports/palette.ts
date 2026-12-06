// The colours of the charts (docs/milestones/M4-dashboard.md, App; docs/milestones/M6-assistant.md, item 9; the dataviz method). The
// eight categorical slots are the reference palette, read from the chart tokens of `app/src/app/globals.css`; the grey is the
// de-emphasis colour of "other".

/** The categorical slots: the most series one chart colours. The projects past them are drawn together as "other". */
export const SERIES_SLOTS = 8;

/** The colour of a categorical slot (0 is the first slot). */
export function slotColor(slot: number): string {
  return `var(--viz-series-${slot + 1})`;
}

/** The colour of the projects drawn together as "other", and of every series that has no slot. */
export const OTHER_COLOR = 'var(--viz-other)';

function byKeyText(first: string, second: string): number {
  return first < second ? -1 : first > second ? 1 : 0;
}

/**
 * The colour slot of each project of one page view. The projects with the most minutes in the range that the view shows take the
 * slots: the first `SERIES_SLOTS` by minutes, a tie going to the key that comes first. They take the slots in key order, so every
 * chart of the view agrees. A project past them, or with no minutes, gets no slot and is drawn together as "other". `totals` are
 * the server's rows of the view, one per project; the page only ranks them. A colour may change when the range or a filter does.
 */
export function slotsByHours(
  totals: readonly { key: string; minutes: number }[],
): Map<string, number> {
  const minutesByKey = new Map<string, number>();
  for (const { key, minutes } of totals) {
    if (minutes > 0) {
      minutesByKey.set(key, (minutesByKey.get(key) ?? 0) + minutes);
    }
  }
  const largest = [...minutesByKey.entries()]
    .sort(
      ([keyFirst, minutesFirst], [keySecond, minutesSecond]) =>
        minutesSecond - minutesFirst || byKeyText(keyFirst, keySecond),
    )
    .slice(0, SERIES_SLOTS)
    .map(([key]) => key)
    .sort(byKeyText);
  return new Map(largest.map((key, slot) => [key, slot]));
}

/** The text colour of chart chrome: the labels, the axes and the legend. Text never takes a series colour. */
export const INK = 'var(--viz-ink)';
export const INK_SECONDARY = 'var(--viz-ink-secondary)';
export const INK_MUTED = 'var(--viz-ink-muted)';
export const GRID = 'var(--viz-grid)';
export const AXIS = 'var(--viz-axis)';
/** The surface colour: a 2px ring of it separates touching marks, so a mark needs no border of its own. */
export const SURFACE = 'var(--viz-surface)';
export const HOVER = 'var(--viz-hover)';
