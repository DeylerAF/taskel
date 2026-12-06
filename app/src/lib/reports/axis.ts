// The scale of an hours axis (docs/milestones/M4-dashboard.md, App). Recharts divides a short domain evenly, which gives
// ticks such as 0,9 and 1,7; this picks round steps that reach the largest value instead.

/** The top value of an axis and the ticks from zero to it, in the axis' own unit. */
export type AxisScale = {
  max: number;
  ticks: number[];
};

/** The round steps, each one a multiple of a power of ten. */
const STEPS = [1, 2, 2.5, 5, 10];

/**
 * A scale from zero that reaches `largest` in about `intervals` steps of a round size (1, 2, 2.5 or 5 times a power of ten).
 * A largest value of zero or less gives the scale from 0 to 1, so that the axis still has a line.
 */
export function niceAxis(largest: number, intervals = 5): AxisScale {
  if (!(largest > 0)) {
    return { max: 1, ticks: [0, 1] };
  }
  const raw = largest / intervals;
  const power = 10 ** Math.floor(Math.log10(raw));
  const step =
    STEPS.map((factor) => factor * power).find((candidate) => candidate >= raw) ?? power * 10;
  const count = Math.ceil(largest / step);
  const ticks = Array.from({ length: count + 1 }, (_, index) => Number((index * step).toFixed(6)));
  return { max: ticks[ticks.length - 1], ticks };
}
