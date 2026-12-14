// Pure command-palette rows and filtering.
//
// Built off `SHORTCUT_LIST` + `SHORTCUT_PALETTE` rather than a second command
// table, so every bound shortcut either appears here with its real key label or
// was explicitly excluded in `shortcuts.ts`. Only chords handled outside
// `SHORTCUT_ACTIONS` (Settings and saved calendar groups) are appended below.

import { groupChordLabel, type CalendarGroup } from './calendargroups';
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
  | { kind: 'calendarGroup'; index: number };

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
