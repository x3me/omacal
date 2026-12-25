// What clicking an event's location does, as the popover reads it.
//
// `clock.svelte.ts`'s shape and reasons: `EventPopover` is opened from four
// places, none of which cares about this, so it is a module-level rune that
// `App` alone writes, seeded from settings and refreshed on every change. A
// failure to read it leaves the click copying, as it always did: a map that
// does not open because a preference could not be recalled is worse than the
// copy the user already knew.
import type { LocationClick } from './settings';

const state = $state<{ choice: LocationClick }>({ choice: 'copy' });

/** Read at the click, so a change in Settings applies to the next one. */
export const locationClick = () => state.choice;

/** `App` only. Called on startup and after every settings change. */
export const setLocationClick = (c: LocationClick) => (state.choice = c);
