import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, test } from 'node:test';
import { slotsByHours } from './palette.ts';

// The contrast of the chart colours, computed from the tokens of app/src/app/globals.css (docs/milestones/M4-dashboard.md, App).
// Every series colour and the grey of "other" reaches 3:1 on the chart surface in both themes: a mark that carries a value
// is a graphical object (WCAG 2.x 1.4.11). Run by `pnpm -C app test`, which scripts/gate.sh runs in the `app` part.

/** The minimum contrast of a mark on its chart surface. */
const MIN_CONTRAST = 3;

/** The categorical slots of the palette (`SERIES_SLOTS` in palette.ts). */
const SLOTS = 8;

const STYLESHEET = path.resolve(import.meta.dirname, '../../app/globals.css');

/** The light theme is the `:root` rule of the stylesheet, the dark theme its `.dark` rule (the app's theme is class based). */
const THEMES = [
  { theme: 'light', selector: ':root' },
  { theme: 'dark', selector: '.dark' },
] as const;

/** The colour tokens of one rule of the stylesheet, by name, as six-digit lower-case hex values. */
function tokensOf(css: string, selector: string): Map<string, string> {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const rule = new RegExp(`^${escaped} \\{([^}]*)\\}`, 'm').exec(css);
  assert.ok(rule, `the stylesheet has no rule ${selector}`);
  const tokens = new Map<string, string>();
  for (const match of rule[1].matchAll(/(--viz-[a-z0-9-]+):\s*(#[0-9a-fA-F]{6})\s*;/g)) {
    tokens.set(match[1], match[2].toLowerCase());
  }
  return tokens;
}

/** The relative luminance of a six-digit hex colour in sRGB (WCAG 2.x). */
function luminance(hex: string): number {
  const [red, green, blue] = [1, 3, 5].map((index) => {
    const channel = parseInt(hex.slice(index, index + 2), 16) / 255;
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

/** The WCAG contrast ratio of two colours, from 1 (no difference) to 21 (black on white). */
function contrastRatio(first: string, second: string): number {
  const brighter = Math.max(luminance(first), luminance(second));
  const darker = Math.min(luminance(first), luminance(second));
  return (brighter + 0.05) / (darker + 0.05);
}

const css = readFileSync(STYLESHEET, 'utf8');

describe('the chart colours', () => {
  test('the contrast ratio follows the WCAG formula', () => {
    assert.equal(Math.round(contrastRatio('#000000', '#ffffff')), 21);
    assert.equal(contrastRatio('#777777', '#777777'), 1);
  });

  for (const { theme, selector } of THEMES) {
    test(`every series colour and the grey of "other" reach 3:1 on the surface in the ${theme} theme`, () => {
      const tokens = tokensOf(css, selector);
      const surface = tokens.get('--viz-surface');
      assert.ok(surface, `the ${theme} theme has no --viz-surface`);
      const marks = [
        ...Array.from({ length: SLOTS }, (_, slot) => `--viz-series-${slot + 1}`),
        '--viz-other',
      ];
      for (const name of marks) {
        const colour = tokens.get(name);
        assert.ok(colour, `the ${theme} theme has no ${name}`);
        const ratio = contrastRatio(colour, surface);
        assert.ok(
          ratio >= MIN_CONTRAST,
          `${theme}: ${name} ${colour} is ${ratio.toFixed(2)}:1 on ${surface}, below ${MIN_CONTRAST}:1`,
        );
      }
    });
  }
});

// The colour slots of one page view (`slotsByHours`, docs/milestones/M6-assistant.md, item 9): the eight projects with the most
// minutes take the slots, in key order, and the rest take none.

describe('the colour slots of a page view', () => {
  test('the eight projects with the most minutes take the slots in key order, and the rest take none', () => {
    // Nine projects: OTH01 has the fewest minutes, so it is the one drawn as "other", although it comes first by key.
    const totals = Array.from({ length: 9 }, (_, index) => ({
      key: `OTH0${index + 1}`,
      minutes: 75 + 15 * index,
    }));
    const slots = slotsByHours(totals);
    assert.equal(slots.has('OTH01'), false);
    assert.deepEqual(
      [...slots.entries()],
      Array.from({ length: 8 }, (_, slot) => [`OTH0${slot + 2}`, slot]),
    );
  });

  test('a tie in minutes goes to the key that comes first', () => {
    const totals = ['I', 'H', 'G', 'F', 'E', 'D', 'C', 'B', 'A'].map((key) => ({
      key,
      minutes: 60,
    }));
    assert.deepEqual([...slotsByHours(totals).keys()], ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H']);
  });

  test('a project with no minutes takes no slot, and fewer projects than slots take the first slots in key order', () => {
    const slots = slotsByHours([
      { key: 'WEB', minutes: 120 },
      { key: 'API', minutes: 0 },
      { key: 'OPS', minutes: 30 },
    ]);
    assert.deepEqual(
      [...slots.entries()],
      [
        ['OPS', 0],
        ['WEB', 1],
      ],
    );
  });

  test('the order of the rows does not change the slots', () => {
    const rows = Array.from({ length: 11 }, (_, index) => ({
      key: `P${String.fromCharCode(65 + ((index * 7) % 11))}`,
      minutes: 10 + ((index * 13) % 17) * 5,
    }));
    assert.deepEqual(
      [...slotsByHours(rows).entries()],
      [...slotsByHours([...rows].reverse()).entries()],
    );
  });
});
