// Pure command-palette rows and filtering.
//
// Built off `SHORTCUT_LIST` + `SHORTCUT_PALETTE` rather than a second command
// table, so every bound shortcut either appears here with its real key label or
// was explicitly excluded in `shortcuts.ts`. Only chords handled outside
// `SHORTCUT_ACTIONS` (Settings and saved calendar groups) are appended below,
// with one row that has no key behind it: the one that opens the calendars,
// a second list of the palette's own (`buildCalendarRows`, and for an address
// typed into it `buildAddCalendarRows`).

import { groupChordLabel, type CalendarGroup } from './calendargroups';
import type { Calendar } from './calendars';
import {
  MOD_LABEL,
  SHORTCUT_LIST,
  SHORTCUT_PALETTE,
  SHORTCUT_TEXT,
  type ShortcutGroup,
  type ShortcutId,
} from './shortcuts';
import { listable } from './filmstrip';
import type { View } from './views';

export type PaletteGroup = ShortcutGroup | 'Calendars';

export type PaletteAction =
  | { kind: 'shortcut'; id: ShortcutId }
  | { kind: 'settings' }
  | { kind: 'calendarGroup'; index: number }
  /** Opens the calendar list in the palette itself; it never leaves it. */
  | { kind: 'calendars' }
  | { kind: 'calendar'; id: number }
  /** Adds the calendar at `address` to Google account `accountId`. */
  | { kind: 'addCalendar'; accountId: number; address: string };

export type PaletteRow = {
  id: string;
  group: PaletteGroup;
  text: string;
  label: string | null;
  keywords: readonly string[];
  action: PaletteAction;
};

export type PaletteContext = {
  view: View;
  eventSelected: boolean;
  calendarGroups: readonly CalendarGroup[];
  calendars: readonly Calendar[];
};

const SHORTCUT_KEYWORDS: Partial<Record<ShortcutId, readonly string[]>> = {
  bigyear: ['ribbon'],
  prev: ['previous'],
  next: ['next'],
  today: ['today', 'now', 'jump'],
  search: ['find'],
  openSelected: ['details', 'inspect'],
  deleteSelected: ['remove'],
  create: ['create', 'add', 'meeting'],
  quickCreate: ['create', 'event'],
  list: ['toggle', 'agenda', 'filmstrip'],
  tasks: ['todo', 'todos', 'checklist', 'toggle'],
  fullscreen: ['fullscreen', 'maximize'],
  about: ['version'],
  // `SHORTCUT_TEXT.help` says "This list" because inside the `?` sheet it names
  // the sheet itself; in the palette that phrase would point at the palette.
  help: ['This list', 'help', 'keys'],
};

function shortcutTextForPalette(id: ShortcutId): string {
  return id === 'help' ? 'Keyboard shortcuts' : SHORTCUT_TEXT[id];
}

export function buildPaletteRows(ctx: PaletteContext): PaletteRow[] {
  const rows: PaletteRow[] = [];

  for (const s of SHORTCUT_LIST) {
    const rule = SHORTCUT_PALETTE[s.id];
    if (rule === 'never') continue;
    if (rule === 'listable' && !listable(ctx.view)) continue;
    if (rule === 'eventSelected' && !ctx.eventSelected) continue;

    rows.push({
      id: `shortcut:${s.id}`,
      group: s.group,
      text: shortcutTextForPalette(s.id),
      label: s.label,
      keywords: SHORTCUT_KEYWORDS[s.id] ?? [],
      action: { kind: 'shortcut', id: s.id },
    });
  }

  rows.push({
    id: 'chord:settings',
    group: 'Doing things',
    text: 'Settings',
    label: `${MOD_LABEL} ,`,
    keywords: ['preferences', 'options', 'accounts'],
    action: { kind: 'settings' },
  });

  // The calendars are a list of their own, one step in. Listed here, a row
  // each, they outnumber the commands several times over on an account with
  // a few shared calendars and task lists, and the palette opened on a wall
  // of them. Ahead of the saved groups, so "cal" and Enter is the way in.
  // Offered only when there is a calendar it could list.
  if (ctx.calendars.some(tickable)) {
    rows.push({
      id: 'calendars',
      group: 'Calendars',
      text: 'Show or hide a calendar…',
      label: null,
      keywords: ['toggle', 'visible'],
      action: { kind: 'calendars' },
    });
  }

  ctx.calendarGroups.forEach((g, index) => {
    rows.push({
      id: `group:${index}`,
      group: 'Calendars',
      text: `Calendar group: ${g.name}`,
      label: groupChordLabel(index),
      keywords: ['show', 'filter'],
      action: { kind: 'calendarGroup', index },
    });
  });

  return rows;
}

/** A calendar whose box in Menu → Calendars can be ticked. A removed calendar
 *  and an "On this device" list are drawn there with the box disabled, so
 *  there is nothing a row for one could do. */
const tickable = (c: Calendar) => c.sync_enabled;

/**
 * The calendar list the `calendars` row opens: one row for each calendar
 * whose box can be ticked, saying what choosing it will do. One calendar at a
 * time — a colleague's, shown for a moment and hidden again — without a group
 * saved for each such moment. In the calendar list's own order.
 *
 * Two accounts often hold a calendar of the same name (Birthdays, Holidays),
 * and two rows reading alike would make the choice a guess, so a name held by
 * more than one says which account it is on.
 */
export function buildCalendarRows(calendars: readonly Calendar[]): PaletteRow[] {
  const listed = calendars.filter(tickable);
  const held = new Map<string, number>();
  for (const c of listed) held.set(c.summary, (held.get(c.summary) ?? 0) + 1);

  return listed.map((c) => {
    const shared = (held.get(c.summary) ?? 0) > 1 && c.account_email !== '';
    const name = shared ? `${c.summary} (${c.account_email})` : c.summary;
    return {
      id: `calendar:${c.id}`,
      group: 'Calendars',
      text: `${c.selected ? 'Hide' : 'Show'} calendar: ${name}`,
      label: null,
      // The account, and the provider's own name for a calendar relabelled
      // here, so either finds it.
      keywords: [c.account_email, c.provider_summary ?? ''].filter((k) => k !== ''),
      action: { kind: 'calendar', id: c.id },
    };
  });
}

const SPECIAL_LATIN: Record<string, string> = {
  ß: 'ss',
  æ: 'ae',
  œ: 'oe',
  ø: 'o',
  ł: 'l',
  đ: 'd',
  ð: 'd',
  þ: 'th',
};

/** Lowercases and strips diacritics so e.g. "equipe" matches "Équipe" and
 *  "préférences" matches "preferences". */
export function foldPaletteText(s: string): string {
  return s
    .normalize('NFD')
    .replace(/\p{M}+/gu, '')
    .toLowerCase()
    .replace(/[ßæœøłđðþ]/g, (ch) => SPECIAL_LATIN[ch] ?? ch);
}

function hasWordPrefix(field: string, token: string): boolean {
  let from = 0;
  while (from <= field.length - token.length) {
    const idx = field.indexOf(token, from);
    if (idx === -1) return false;
    if (idx === 0 || !/[\p{L}\p{N}]/u.test(field[idx - 1])) return true;
    from = idx + 1;
  }
  return false;
}

/** Filters rows case- and accent-insensitively across text, group and keywords.
 *  Every whitespace-separated query word must match; rows where every query
 *  word starts a word rank ahead of mid-word matches, keeping table order on
 *  ties. */
export function filterPaletteRows<
  T extends { text: string; group: string; keywords?: readonly string[] },
>(rows: readonly T[], query: string): T[] {
  const folded = foldPaletteText(query).trim();
  if (folded === '') return [...rows];
  const tokens = folded.split(/\s+/);

  const hits: { row: T; rank: 0 | 1; index: number }[] = [];
  for (let index = 0; index < rows.length; index++) {
    const row = rows[index];
    const fields = [
      foldPaletteText(row.text),
      foldPaletteText(row.group),
      ...(row.keywords ?? []).map(foldPaletteText),
    ];

    let allWordPrefix = true;
    let matchedAll = true;
    for (const token of tokens) {
      if (fields.some((f) => hasWordPrefix(f, token))) continue;
      if (fields.some((f) => f.includes(token))) {
        allWordPrefix = false;
        continue;
      }
      matchedAll = false;
      break;
    }

    if (matchedAll) {
      hits.push({ row, rank: allWordPrefix ? 0 : 1, index });
    }
  }

  hits.sort((a, b) => a.rank - b.rank || a.index - b.index);
  return hits.map((h) => h.row);
}

/** `name@host.tld` with one `@` and no space: the shape of a Google calendar's
 *  id, a person's address and a holiday calendar's alike. The backend applies
 *  the same rule (`is_calendar_address`), so no row is offered for something
 *  it would refuse as no address. */
const CALENDAR_ADDRESS = /^[^\s@]+@[^\s@.]+\.[^\s@]+$/;

/** The Google accounts among `calendars`, in the list's order. Every Google
 *  account has a calendar (its primary), so the calendar list holds them all. */
function googleAccounts(calendars: readonly Calendar[]): { id: number; email: string }[] {
  const seen = new Map<number, string>();
  for (const c of calendars) if (c.provider === 'google') seen.set(c.account_id, c.account_email);
  return [...seen].map(([id, email]) => ({ id, email }));
}

/** Whether the calendar list can add a calendar by its address at all, which
 *  the palette's field then says: an address means something to Google alone. */
export const canAddCalendar = (calendars: readonly Calendar[]) => googleAccounts(calendars).length > 0;

/**
 * What the calendar list offers for an address typed into it: a row that adds
 * the calendar at that address to a Google account, after whatever calendars
 * the address found. A colleague's calendar is the case. It is not in the
 * list until it has been added once, and its address is the one thing known
 * about it.
 *
 * One row for each Google account, since only the account asked knows whether
 * the calendar is shared with it. An account on the address's own domain
 * comes first, as a colleague's is, so Enter takes the likely one. With one
 * Google account the row does not name it.
 *
 * An account that already lists a calendar under that address is not offered
 * it again: Google names a person's calendar by their address, and that name
 * is kept beside any label given here. The check is by name, so it misses a
 * calendar its owner renamed; the row is then offered for a calendar that is
 * already here, and choosing it shows that calendar. A calendar removed here
 * is offered, which is how it comes back.
 */
export function buildAddCalendarRows(calendars: readonly Calendar[], typed: string): PaletteRow[] {
  const address = typed.trim();
  if (!CALENDAR_ADDRESS.test(address)) return [];

  const accounts = googleAccounts(calendars);
  const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
  const domain = (a: string) => a.slice(a.lastIndexOf('@') + 1);
  const listedOn = (accountId: number) => calendars.some((c) =>
    c.account_id === accountId && tickable(c) && same(c.provider_summary ?? c.summary, address));
  const distance = (a: { email: string }) => (same(domain(a.email), domain(address)) ? 0 : 1);

  return accounts
    .filter((a) => !listedOn(a.id))
    .sort((a, b) => distance(a) - distance(b))
    .map((a) => ({
      id: `add-calendar:${a.id}`,
      group: 'Calendars',
      text: accounts.length > 1 ? `Add calendar: ${address} (on ${a.email})` : `Add calendar: ${address}`,
      label: null,
      keywords: [],
      action: { kind: 'addCalendar', accountId: a.id, address },
    }));
}
