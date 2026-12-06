import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { niceAxis } from './axis.ts';

// The ticks of the hours axes. Each expected scale is worked out by hand: five intervals of the raw step, rounded up to 1, 2, 2.5,
// 5 or 10 times a power of ten, and the top value a whole number of steps.

describe('the scale of an hours axis', () => {
  test('a largest value of 3,3 hours gives steps of one hour to 4', () => {
    // raw 0,66 -> power 0,1 -> the first round step from 0,66 is 1
    assert.deepEqual(niceAxis(3.3), { max: 4, ticks: [0, 1, 2, 3, 4] });
  });

  test('a largest value of 22,1 hours gives steps of five hours to 25', () => {
    // raw 4,42 -> power 1 -> the first round step from 4,42 is 5
    assert.deepEqual(niceAxis(22.1), { max: 25, ticks: [0, 5, 10, 15, 20, 25] });
  });

  test('a largest value of 66,3 hours gives steps of twenty hours to 80', () => {
    // raw 13,26 -> power 10 -> the first round step from 13,26 is 20
    assert.deepEqual(niceAxis(66.3), { max: 80, ticks: [0, 20, 40, 60, 80] });
  });

  test('an empty axis still has a scale from 0 to 1', () => {
    assert.deepEqual(niceAxis(0), { max: 1, ticks: [0, 1] });
  });

  test('every tick is a multiple of the step and the top value reaches the largest', () => {
    for (const largest of [0.4, 1.7, 9.2, 45.3, 120, 310.5]) {
      const { max, ticks } = niceAxis(largest);
      assert.ok(max >= largest, `${largest} is above ${max}`);
      const step = ticks[1];
      assert.ok(step > 0);
      ticks.forEach((tick, index) => assert.equal(tick, Number((index * step).toFixed(6))));
    }
  });
});
