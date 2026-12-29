import { test, expect } from '@playwright/test';
import { clampToViewport, placeDropdown, placePopover } from '../src/lib/position';

const VIEW = { width: 1200, height: 800 };
const POP = { width: 320, height: 400 };

test.describe('placePopover', () => {
  test('opens to the right of the anchor when there is room', () => {
    const p = placePopover({ top: 100, left: 200, width: 120, height: 40 }, POP, VIEW);
    expect(p.left).toBe(328); // 200 + 120 + 8
    expect(p.top).toBe(100);
  });

  test('flips to the left when it would run off the right edge', () => {
    const p = placePopover({ top: 100, left: 1000, width: 120, height: 40 }, POP, VIEW);
    expect(p.left).toBe(672); // 1000 - 320 - 8
  });

  test('clamps rather than flipping off the left edge too', () => {
    // A narrow viewport where neither side fits: stay on screen and overlap
    // rather than render half off it.
    const p = placePopover({ top: 100, left: 10, width: 40, height: 40 }, POP,
                           { width: 360, height: 800 });
    expect(p.left).toBeGreaterThanOrEqual(8);
    expect(p.left + POP.width).toBeLessThanOrEqual(360 - 8);
  });

  test('a low anchor lifts the popover to stay on screen', () => {
    const p = placePopover({ top: 700, left: 200, width: 120, height: 40 }, POP, VIEW);
    expect(p.top + POP.height).toBeLessThanOrEqual(800 - 8);
    expect(p.top).toBeGreaterThanOrEqual(8);
  });

  test('a popover taller than the viewport pins to the top', () => {
    const p = placePopover({ top: 300, left: 200, width: 120, height: 40 },
                           { width: 320, height: 900 }, VIEW);
    expect(p.top).toBe(8);
  });

  test('a popover wider than the viewport pins to the left', () => {
    const p = placePopover({ top: 100, left: 200, width: 120, height: 40 },
                           { width: 1300, height: 400 }, VIEW);
    expect(p.left).toBe(8);
  });
});

/**
 * `placeDropdown`: the date calendar and the time list, drawn fixed so the
 * Tasks pane's scrolling rows cannot clip them (2026-09-17).
 */
test.describe('placeDropdown', () => {
  const VIEW = { width: 1000, height: 700 };
  const CAL = { width: 226, height: 219 };
  const field = (left: number, top: number) => ({ left, top, width: 150, height: 26 });

  test('opens under the field, left-aligned with it', () => {
    expect(placeDropdown(field(40, 300), CAL, VIEW)).toEqual({ top: 330, left: 40 });
  });

  test('opens above when there is no room below and room above', () => {
    expect(placeDropdown(field(40, 600), CAL, VIEW)).toEqual({ top: 600 - 4 - 219, left: 40 });
  });

  test('stays below, pulled up into the window, when neither side has room', () => {
    const short = { width: 1000, height: 300 };
    expect(placeDropdown(field(40, 60), CAL, short)).toEqual({ top: 300 - 219 - 8, left: 40 });
  });

  test('is pulled back inside the right edge', () => {
    expect(placeDropdown(field(900, 100), CAL, VIEW).left).toBe(1000 - 226 - 8);
  });

  test('a popup wider than the window pins to its left margin', () => {
    expect(placeDropdown(field(100, 100), { width: 1200, height: 100 }, VIEW).left).toBe(8);
  });
});

test.describe('clampToViewport', () => {
  test('leaves a box that already fits untouched', () => {
    expect(clampToViewport({ top: 120, left: 300 }, POP, VIEW)).toEqual({ top: 120, left: 300 });
  });

  test('clamps all four edges to the 8px margin', () => {
    expect(clampToViewport({ top: -40, left: -20 }, POP, VIEW)).toEqual({ top: 8, left: 8 });
    expect(clampToViewport({ top: 500, left: 950 }, POP, VIEW)).toEqual({
      top: 800 - 400 - 8,
      left: 1200 - 320 - 8,
    });
  });

  test('pins a box larger than the viewport to the top-left margin', () => {
    expect(clampToViewport({ top: 200, left: 200 }, { width: 1400, height: 950 }, VIEW))
      .toEqual({ top: 8, left: 8 });
  });

  test('respects a custom margin', () => {
    expect(clampToViewport({ top: 0, left: 1000 }, POP, VIEW, 16)).toEqual({
      top: 16,
      left: 1200 - 320 - 16,
    });
  });
});
