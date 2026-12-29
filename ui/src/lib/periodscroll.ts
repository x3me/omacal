// Month/Year period paging — the decisions behind the wheel and swipe
// listeners, with no DOM and no clock of its own. Spec:
// `docs/superpowers/specs/2026-10-06-omacal-month-year-paging-design.md`.
//
// `App` owns the listeners and the animated snap; this module owns only *when*
// a gesture has earned a page, and how long the tail is muted afterwards, so
// each rule can be tested directly (the reason `zoom.ts` and `weekwindow.ts`
// are shaped the same way). A gesture moves exactly one period: a wheel's
// momentum is not a second gesture, and a slow drag is not one at all.

import {
  MOMENTUM_GAP_MS, NO_DECAY, STRONG_SWIPE_MIN_PX, STRONG_SWIPE_PX_PER_MS,
  decayStep, momentumBegun, momentumTail, velocityOf, type DecayRun, type PanSample,
} from './weekwindow';

/** Vertical wheel travel, in px, gathered before a page is earned. One mouse
 *  notch (~100px) clears it in a single event; a trackpad's many small events
 *  need a few, which is what stops a stray two-finger wobble from paging. */
export const PAGE_THRESHOLD_PX = 50;

/** Forget sub-threshold travel after the hand has been idle, and end a roll of
 *  a mouse wheel. */
export const PAGE_IDLE_MS = 180;

/** An event this large after a pause is a mouse wheel's notch, not a finger
 *  touching down: the recorded MacBook swipes all start at 3 px or less. */
export const NOTCH_MIN_PX = 20;

/** The snap's travel time and easing, shared with `App`'s animated page. */
export const PAGE_SLIDE_MS = 260;
export const PAGE_EASE = 'cubic-bezier(.22,.61,.36,1)';

/** One gesture's gathered travel and the last page's momentum. Sign is the direction: positive
 *  is down/forward. */
export type PageAccumulator = {
  acc: number;
  tail: { at: number; sign: number; abs: number; peak: number; decay: DecayRun } | null;
};

export function newAccumulator(): PageAccumulator {
  return { acc: 0, tail: null };
}

/** Consume momentum after a page, but let a new stroke build its own travel.
 *  Week's measured inter-frame gap separates strokes even at a quick cadence.
 *  If a hand interrupts a fading tail without a gap, its reversal or renewed
 *  acceleration is also distinguishable from the previous swipe. */
export function wheelPage(
  a: PageAccumulator, dy: number, now: number,
): { acc: PageAccumulator; page: -1 | 0 | 1 } {
  if (dy === 0) return { acc: a, page: 0 };
  const sign = Math.sign(dy);
  const abs = Math.abs(dy);
  let tail = a.tail;
  let travel = a.acc;
  if (tail && now - tail.at > MOMENTUM_GAP_MS) {
    // Notches come further apart than a trackpad's frames, so the gap alone
    // turned six months for one roll of a mouse wheel. A roll is one gesture
    // until the wheel goes quiet or turns back.
    if (sign === tail.sign && abs >= NOTCH_MIN_PX && now - tail.at < PAGE_IDLE_MS) {
      return { acc: { acc: 0, tail: { ...tail, at: now } }, page: 0 };
    }
    tail = null;
    travel = 0;
  }
  if (tail && sign === tail.sign) {
    // At finger lift the deltas can dip before macOS starts momentum faster.
    // Only a jump after Week's detector has seen momentum can be a new push.
    const inMomentum = momentumBegun(tail.decay);
    const faded = inMomentum && tail.abs <= tail.peak / 3;
    if (!faded || momentumTail(tail, dy, now)) {
      // Remember the onset even when the last few pixels no longer decay steadily.
      const decay = inMomentum ? tail.decay : decayStep(tail.decay, dy);
      const next = { at: now, sign, abs, peak: Math.max(tail.peak, abs), decay };
      return { acc: { acc: 0, tail: next }, page: 0 };
    }
    tail = null;
    travel = 0;
  }
  travel += dy;
  if (Math.abs(travel) < PAGE_THRESHOLD_PX) {
    // Keep the clock moving while a reversal gathers enough travel to page.
    return { acc: { acc: travel, tail: tail && { ...tail, at: now } }, page: 0 };
  }
  const next = { at: now, sign, abs, peak: abs, decay: decayStep(NO_DECAY, dy) };
  return { acc: { acc: 0, tail: next }, page: travel > 0 ? 1 : -1 };
}

/** End the gesture: drop sub-threshold travel so it cannot be resumed by the
 *  next one. Idempotent, and returns the same object when there is nothing to
 *  clear. */
export function resetAccumulator(a: PageAccumulator): PageAccumulator {
  return a.acc === 0 ? a : { ...a, acc: 0 };
}

/** Whether `user` prefers reduced motion — the snap becomes an instant swap,
 *  still exactly one period. Reads the media query only; a caller that cannot
 *  (`matchMedia` missing in a test) gets `false`, i.e. the animated default. */
export function prefersReducedMotion(): boolean {
  return typeof window !== 'undefined'
    && typeof window.matchMedia === 'function'
    && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** A vertical swipe's page intent, from its net finger travel (px, positive
 *  down) and the samples gathered along the way. Reuses `#118`'s measured
 *  strong-swipe rule — a minimum distance *and* a speed of the hand — but none
 *  of its track or spring: Month/Year have no day-column track to slide, so a
 *  gentle swipe deliberately does nothing rather than following the finger
 *  (ticket 08). */
export function swipePage(travelPx: number, samples: PanSample[]): -1 | 0 | 1 {
  if (Math.abs(travelPx) < STRONG_SWIPE_MIN_PX) return 0;
  if (Math.abs(velocityOf(samples)) < STRONG_SWIPE_PX_PER_MS) return 0;
  // Content-drag direction, so the sheet follows the finger: finger up
  // (negative travel) is forward. Thunderbird's month view does the same, and
  // it is the opposite of the wheel's down-as-forward only because a drag moves
  // content while a wheel moves the viewport (ticket 06).
  return travelPx < 0 ? 1 : -1;
}
