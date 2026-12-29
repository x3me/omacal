import { test, expect } from '@playwright/test';
import {
  PAGE_IDLE_MS, PAGE_THRESHOLD_PX,
  newAccumulator, resetAccumulator, swipePage, wheelPage,
} from '../src/lib/periodscroll';
import type { PanSample } from '../src/lib/weekwindow';
import { MACOS_GESTURES, type Wheel } from './macos-trackpad';

// The samples a swipe handler gathers: incremental vertical travel, px, stamped
// on `performance.now()`'s clock. `velocityOf` sums the field called `days`,
// which for this gesture carries pixels — see `swipePage`'s comment.
const samples = (...px: number[]): PanSample[] =>
  px.map((d, i) => ({ t: i * 16, days: d }));

// Replay the recorded horizontal travel on the vertical axis at its original cadence.
function wheelPages(events: Wheel[]): number[] {
  let a = newAccumulator();
  let now = 0;
  const pages: number[] = [];
  for (const [dt, dy] of events) {
    now += dt;
    const r = wheelPage(a, dy, now);
    a = r.acc;
    if (r.page) pages.push(r.page);
  }
  return pages;
}

test.describe('the wheel page accumulator', () => {
  test('one mouse notch earns exactly one page', () => {
    const r = wheelPage(newAccumulator(), 100, 1000);
    expect(r.page).toBe(1);
    // Spent, not carried: the next notch must still be a whole threshold.
    expect(r.acc.acc).toBe(0);
  });

  test('down is forward, up is back', () => {
    expect(wheelPage(newAccumulator(), 100, 0).page).toBe(1);
    expect(wheelPage(newAccumulator(), -100, 0).page).toBe(-1);
  });

  test('small trackpad events gather, and only cross on the threshold', () => {
    let a = newAccumulator();
    const first = wheelPage(a, 20, 0);
    expect(first.page).toBe(0);
    a = first.acc;
    const second = wheelPage(a, 20, 16);
    expect(second.page).toBe(0); // 40 < 50
    a = second.acc;
    const third = wheelPage(a, 20, 32);
    expect(third.page).toBe(1); // 60 >= 50
  });

  test('the lock re-arms on every tail event, then a quiet gap frees it', () => {
    const first = wheelPage(newAccumulator(), 100, 1000);
    expect(first.page).toBe(1);
    let a = first.acc;
    // The tail: dense events, each dropped and each re-arming the lock, so the
    // gesture stays one page however long the momentum runs.
    for (let t = 1016; t < 2000; t += 16) {
      const r = wheelPage(a, 100, t);
      expect(r.page).toBe(0);
      a = r.acc;
    }
    // Quiet past the idle window ends the gesture, so the next flick is a new
    // one and earns its page.
    const fresh = wheelPage(a, 100, 2000 + PAGE_IDLE_MS + 20);
    expect(fresh.page).toBe(1);
  });

  test('consecutive trackpad strokes each page, even at a quick cadence', () => {
    let a = newAccumulator();
    const pages: number[] = [];
    for (const [start, sign] of [[0, 1], [144, 1], [288, -1], [432, -1]]) {
      for (const [i, travel] of [5, 12, 20, 17, 7, 3].entries()) {
        const r = wheelPage(a, sign * travel, start + i * 12);
        a = r.acc;
        if (r.page) pages.push(r.page);
      }
    }
    expect(pages).toEqual([1, 1, -1, -1]);
  });

  test('one roll of a mouse wheel is one page, however far apart its notches', () => {
    for (const gap of [16, 60, 90, 120, 170]) {
      expect(wheelPages(Array.from({ length: 6 }, (): Wheel => [gap, 120])), `${gap} ms`).toEqual([1]);
    }
    // macOS speeds a wheel up as it turns, so its notches are not all alike.
    expect(wheelPages([4, 40, 120, 200, 240, 160, 40, 40].map((dy): Wheel => [70, dy]))).toEqual([1]);
  });

  test('a mouse wheel pages again once it has been quiet, or turns back', () => {
    expect(wheelPages([[0, 120], [70, 120], [200, 120], [70, 120]])).toEqual([1, 1]);
    expect(wheelPages([[0, 120], [70, 120], [100, -120], [70, -120]])).toEqual([1, -1]);
  });

  test('a firm reversal can page back immediately during momentum', () => {
    let a = wheelPage(newAccumulator(), 80, 0).acc;
    const pages: number[] = [];
    for (const [i, dy] of [22, 14, 8, -4, -18, -32].entries()) {
      const r = wheelPage(a, dy, 12 + i * 12);
      a = r.acc;
      if (r.page) pages.push(r.page);
    }
    expect(pages).toEqual([-1]);
  });

  test('a reversal spread over several frames still reaches the threshold', () => {
    let a = wheelPage(newAccumulator(), 80, 0).acc;
    const pages = [];
    for (let t = 12; t <= 84; t += 12) {
      const r = wheelPage(a, -8, t);
      a = r.acc;
      if (r.page) pages.push(r.page);
    }
    expect(pages).toEqual([-1]);
  });

  test('each recorded MacBook flick pages exactly once in its direction', () => {
    for (const { gesture, swipes } of MACOS_GESTURES) {
      for (const [i, { kind, events }] of swipes.entries()) {
        if (kind !== 'flick') continue;
        const direction = Math.sign(events[0][1]);
        expect.soft(wheelPages(events), `gesture ${gesture}, swipe ${i}`).toEqual([direction]);
      }
    }
  });

  test('a fresh push can interrupt a fading tail only after momentum has begun', () => {
    const pages = (...deltas: number[]) => wheelPages(deltas.map((dy) => [12, dy]));
    const decay = [60, 54, 49, 44, 40, 36];
    const dipAndPush = [30, 15, 7, 3, 12, 25, 30];
    // At finger lift the jump can be the start of macOS momentum.
    expect(pages(60, ...dipAndPush)).toEqual([1]);
    // A bump while momentum is still strong belongs to the same flick.
    expect(pages(...decay, 60)).toEqual([1]);
    // Once momentum has faded, the same dip and push earns a new page without a pause.
    expect(pages(...decay, ...dipAndPush)).toEqual([1, 1]);
  });

  test('a long momentum tail pages exactly once', () => {
    // The review's pin (2026-10-08): a touchpad emits for a second or more
    // after the hand leaves, and a fixed lock lapses mid-tail and pages again.
    let a = newAccumulator();
    let pages = 0;
    for (let t = 0; t <= 1500; t += 16) {
      const r = wheelPage(a, 120, t);
      a = r.acc;
      if (r.page !== 0) pages += 1;
    }
    expect(pages).toBe(1);
  });

  test('a slow drag cannot bank travel across gestures', () => {
    let a = wheelPage(newAccumulator(), PAGE_THRESHOLD_PX - 10, 0).acc;
    a = resetAccumulator(a);
    // The same sub-threshold travel again would otherwise add up to a page.
    expect(wheelPage(a, PAGE_THRESHOLD_PX - 10, 10).page).toBe(0);
  });
});

test.describe('the swipe page decision', () => {
  test('a strong, far-enough swipe pages; direction follows the finger', () => {
    expect(swipePage(-80, samples(-40, -40))).toBe(1); // finger up = forward
    expect(swipePage(80, samples(40, 40))).toBe(-1); // finger down = back
  });

  test('too gentle or too short does nothing', () => {
    // Fast but a twitch: under the 40px floor.
    expect(swipePage(-20, samples(-20, -10))).toBe(0);
    // Far but slow: a deliberate drag, not a flick.
    expect(swipePage(-60, samples(-3, -2, -2, -3))).toBe(0);
  });
});
