use crate::backend::commands::UiEvent;
use super::filmstrip::ListDay;
use super::views::View;

// ---------------------------------------------------------------------------
// keyboardnav.ts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardCursor {
    pub day_start_ms: i64,
    pub event_id: Option<i64>,
    pub event_start_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorMove {
    pub cursor: KeyboardCursor,
    pub overflow: Option<i8>,
}

pub fn day_cursor(day_start_ms: i64) -> KeyboardCursor {
    KeyboardCursor {
        day_start_ms,
        event_id: None,
        event_start_ms: None,
    }
}

pub fn cursor_names_event(cursor: KeyboardCursor, day_start_ms: i64, event: &UiEvent) -> bool {
    cursor.day_start_ms == day_start_ms
        && cursor.event_id == Some(event.id)
        && cursor.event_start_ms == Some(event.start_ms)
}

pub fn event_at_cursor(days: &[ListDay], cursor: KeyboardCursor) -> Option<UiEvent> {
    let day = days.iter().find(|d| d.start_ms == cursor.day_start_ms)?;
    if cursor.event_id.is_none() || cursor.event_start_ms.is_none() {
        return None;
    }
    day.events
        .iter()
        .find(|e| cursor_names_event(cursor, day.start_ms, e))
        .cloned()
}

fn event_cursor(day: &ListDay, event: &UiEvent) -> KeyboardCursor {
    KeyboardCursor {
        day_start_ms: day.start_ms,
        event_id: Some(event.id),
        event_start_ms: Some(event.start_ms),
    }
}

pub fn move_day(days: &[ListDay], cursor: KeyboardCursor, dir: i8) -> CursorMove {
    let Some(i) = days.iter().position(|d| d.start_ms == cursor.day_start_ms) else {
        return CursorMove {
            cursor,
            overflow: Some(dir),
        };
    };
    let next_idx = if dir < 0 {
        i.checked_sub(1)
    } else {
        i.checked_add(1).filter(|&idx| idx < days.len())
    };
    match next_idx {
        Some(idx) => CursorMove {
            cursor: day_cursor(days[idx].start_ms),
            overflow: None,
        },
        None => CursorMove {
            cursor,
            overflow: Some(dir),
        },
    }
}

pub fn move_event(
    days: &[ListDay],
    cursor: KeyboardCursor,
    dir: i8,
    now_ms: Option<i64>,
) -> CursorMove {
    let Some(day_index) = days.iter().position(|d| d.start_ms == cursor.day_start_ms) else {
        return CursorMove {
            cursor,
            overflow: Some(dir),
        };
    };

    let day = &days[day_index];
    let day_only = cursor.event_id.is_none() || cursor.event_start_ms.is_none();
    let event_index = if day_only {
        None
    } else {
        day.events
            .iter()
            .position(|e| cursor_names_event(cursor, day.start_ms, e))
    };

    if day_only && !day.events.is_empty() {
        let chosen = if let Some(now) = now_ms.filter(|&n| n >= day.start_ms && n < day.end_ms) {
            if dir > 0 {
                day.events
                    .iter()
                    .find(|c| !c.is_all_day && c.end_ms > now)
            } else {
                day.events
                    .iter()
                    .rev()
                    .find(|c| !c.is_all_day && c.start_ms <= now)
            }
        } else if dir > 0 {
            day.events.first()
        } else {
            day.events.last()
        };
        if let Some(ev) = chosen {
            return CursorMove {
                cursor: event_cursor(day, ev),
                overflow: None,
            };
        }
    } else if event_index.is_none() && !day.events.is_empty() {
        let ev = if dir > 0 {
            day.events.first()
        } else {
            day.events.last()
        };
        if let Some(ev) = ev {
            return CursorMove {
                cursor: event_cursor(day, ev),
                overflow: None,
            };
        }
    }

    if let Some(idx) = event_index {
        let next_in_day = if dir > 0 {
            day.events.get(idx + 1)
        } else if idx > 0 {
            day.events.get(idx - 1)
        } else {
            None
        };
        if let Some(ev) = next_in_day {
            return CursorMove {
                cursor: event_cursor(day, ev),
                overflow: None,
            };
        }
    }

    if dir > 0 {
        for d in &days[day_index + 1..] {
            if let Some(ev) = d.events.first() {
                return CursorMove {
                    cursor: event_cursor(d, ev),
                    overflow: None,
                };
            }
        }
    } else {
        for d in days[..day_index].iter().rev() {
            if let Some(ev) = d.events.last() {
                return CursorMove {
                    cursor: event_cursor(d, ev),
                    overflow: None,
                };
            }
        }
    }

    CursorMove {
        cursor,
        overflow: Some(dir),
    }
}

// ---------------------------------------------------------------------------
// shortcuts.ts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutGroup {
    Views,
    GettingAround,
    DoingThings,
}

impl ShortcutGroup {
    pub const ALL: [Self; 3] = [Self::Views, Self::GettingAround, Self::DoingThings];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Views => "Views",
            Self::GettingAround => "Getting around",
            Self::DoingThings => "Doing things",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutId {
    Day,
    Week,
    Month,
    Year,
    BigYear,
    Prev,
    Next,
    PrevDay,
    NextDay,
    PrevEvent,
    NextEvent,
    Today,
    Search,
    OpenSelected,
    DeleteSelected,
    Create,
    QuickCreate,
    List,
    Tasks,
    Fullscreen,
    About,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteRule {
    Always,
    Listable,
    EventSelected,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub id: ShortcutId,
    pub key: &'static str,
    pub aliases: &'static [&'static str],
    pub label: &'static str,
    pub group: ShortcutGroup,
    pub text: &'static str,
    pub hint: Option<&'static str>,
    pub view: Option<View>,
    pub consumes: bool,
    pub palette_rule: PaletteRule,
}

pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        id: ShortcutId::Day,
        key: "1",
        aliases: &[],
        label: "1",
        group: ShortcutGroup::Views,
        text: "Day",
        hint: None,
        view: Some(View::Day),
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::Week,
        key: "2",
        aliases: &[],
        label: "2",
        group: ShortcutGroup::Views,
        text: "Week",
        hint: None,
        view: Some(View::Week),
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::Month,
        key: "3",
        aliases: &[],
        label: "3",
        group: ShortcutGroup::Views,
        text: "Month",
        hint: None,
        view: Some(View::Month),
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::Year,
        key: "4",
        aliases: &[],
        label: "4",
        group: ShortcutGroup::Views,
        text: "Year",
        hint: None,
        view: Some(View::Year),
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::BigYear,
        key: "5",
        aliases: &[],
        label: "5",
        group: ShortcutGroup::Views,
        text: "Big Year",
        hint: None,
        view: Some(View::BigYear),
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::Prev,
        key: "h",
        aliases: &[],
        label: "h",
        group: ShortcutGroup::GettingAround,
        text: "Back one step",
        hint: Some("a day, a week, a month — whatever the view shows"),
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::Next,
        key: "l",
        aliases: &[],
        label: "l",
        group: ShortcutGroup::GettingAround,
        text: "Forward one step",
        hint: Some("a day, a week, a month — whatever the view shows"),
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::PrevDay,
        key: "b",
        aliases: &[],
        label: "b",
        group: ShortcutGroup::GettingAround,
        text: "Previous day",
        hint: Some("select the previous day"),
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Never,
    },
    Shortcut {
        id: ShortcutId::NextDay,
        key: "w",
        aliases: &[],
        label: "w",
        group: ShortcutGroup::GettingAround,
        text: "Next day",
        hint: Some("select the next day"),
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Never,
    },
    Shortcut {
        id: ShortcutId::PrevEvent,
        key: "k",
        aliases: &[],
        label: "k",
        group: ShortcutGroup::GettingAround,
        text: "Previous event",
        hint: Some("up, then into the previous day"),
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Never,
    },
    Shortcut {
        id: ShortcutId::NextEvent,
        key: "j",
        aliases: &[],
        label: "j",
        group: ShortcutGroup::GettingAround,
        text: "Next event",
        hint: Some("down, then into the next day"),
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Never,
    },
    Shortcut {
        id: ShortcutId::Today,
        key: "t",
        aliases: &[],
        label: "t",
        group: ShortcutGroup::GettingAround,
        text: "Back to today",
        hint: None,
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::Search,
        key: "/",
        aliases: &[],
        label: "/",
        group: ShortcutGroup::GettingAround,
        text: "Search",
        hint: None,
        view: None,
        consumes: true,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::OpenSelected,
        key: "o",
        aliases: &["enter"],
        label: "o / Enter",
        group: ShortcutGroup::DoingThings,
        text: "Open the selected event",
        hint: None,
        view: None,
        consumes: true,
        palette_rule: PaletteRule::EventSelected,
    },
    Shortcut {
        id: ShortcutId::DeleteSelected,
        key: "backspace",
        aliases: &[],
        label: "Backspace",
        group: ShortcutGroup::DoingThings,
        text: "Delete the selected event (asks first)",
        hint: None,
        view: None,
        consumes: true,
        palette_rule: PaletteRule::EventSelected,
    },
    Shortcut {
        id: ShortcutId::Create,
        key: "n",
        aliases: &[],
        label: "n",
        group: ShortcutGroup::DoingThings,
        text: "New event",
        hint: None,
        view: None,
        consumes: true,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::QuickCreate,
        key: "q",
        aliases: &[],
        label: "q",
        group: ShortcutGroup::DoingThings,
        text: "Quick add from natural language",
        hint: None,
        view: None,
        consumes: true,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::List,
        key: "f",
        aliases: &[],
        label: "f",
        group: ShortcutGroup::DoingThings,
        text: "Switch between the grid and the list",
        hint: None,
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Listable,
    },
    Shortcut {
        id: ShortcutId::Tasks,
        key: "x",
        aliases: &[],
        label: "x",
        group: ShortcutGroup::DoingThings,
        text: "Show or hide Tasks",
        hint: None,
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::Fullscreen,
        key: "f11",
        aliases: &[],
        label: "F11",
        group: ShortcutGroup::DoingThings,
        text: "Full screen",
        hint: None,
        view: None,
        consumes: true,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::About,
        key: "f1",
        aliases: &[],
        label: "F1",
        group: ShortcutGroup::DoingThings,
        text: "About OmaCal",
        hint: None,
        view: None,
        consumes: true,
        palette_rule: PaletteRule::Always,
    },
    Shortcut {
        id: ShortcutId::Help,
        key: "?",
        aliases: &[],
        label: "?",
        group: ShortcutGroup::DoingThings,
        text: "This list",
        hint: None,
        view: None,
        consumes: false,
        palette_rule: PaletteRule::Always,
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChordDoc {
    pub label: String,
    pub text: &'static str,
    pub hint: Option<&'static str>,
}

pub const fn mod_label() -> &'static str {
    if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" }
}

pub fn chords() -> Vec<ChordDoc> {
    let m = mod_label();
    let alt = if m == "⌘" { "Option" } else { "Alt" };
    vec![
        ChordDoc {
            label: format!("{m} K / {m} Shift P"),
            text: "Command palette",
            hint: None,
        },
        ChordDoc {
            label: format!("{m} F"),
            text: "Open search",
            hint: None,
        },
        ChordDoc {
            label: format!("{m} ,"),
            text: "Open settings",
            hint: None,
        },
        ChordDoc {
            label: format!("{m} C"),
            text: "Copy the event",
            hint: Some("with its popover open — click the event first"),
        },
        ChordDoc {
            label: format!("{m} V"),
            text: "Paste as a new event",
            hint: Some("opens the form on the day you are looking at, to fine-tune first"),
        },
        ChordDoc {
            label: format!("{m} ="),
            text: "Taller hours",
            hint: Some("Day and Week — a trackpad pinch or Ctrl+scroll over the grid does the same"),
        },
        ChordDoc {
            label: format!("{m} -"),
            text: "Shorter hours",
            hint: None,
        },
        ChordDoc {
            label: format!("{m} 0"),
            text: "Hours back to their usual height",
            hint: None,
        },
        ChordDoc {
            label: format!("{m} 1–9"),
            text: "Show a saved calendar group",
            hint: Some("the Nth group in the header switcher — it shows those calendars and hides the rest"),
        },
        ChordDoc {
            label: format!("{alt} drag"),
            text: "Create over an existing event",
            hint: Some("Day and Week — hold the key before dragging to select a new time range"),
        },
    ]
}

pub fn edit_chords() -> Vec<ChordDoc> {
    let m = mod_label();
    vec![ChordDoc {
        label: format!("{m} Enter"),
        text: "Save edits",
        hint: Some("from anywhere in the edit form"),
    }]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventShortcutId {
    Edit,
    Delete,
    Yes,
    Maybe,
    No,
    Hide,
    Join,
    Link,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventShortcut {
    pub id: EventShortcutId,
    pub key: &'static str,
    pub aliases: &'static [&'static str],
    pub label: &'static str,
    pub text: &'static str,
}

pub const EVENT_SHORTCUTS: &[EventShortcut] = &[
    EventShortcut {
        id: EventShortcutId::Edit,
        key: "e",
        aliases: &[],
        label: "e",
        text: "Edit event",
    },
    EventShortcut {
        id: EventShortcutId::Delete,
        key: "d",
        aliases: &["backspace"],
        label: "d / Backspace",
        text: "Delete event (asks first)",
    },
    EventShortcut {
        id: EventShortcutId::Yes,
        key: "y",
        aliases: &[],
        label: "y",
        text: "RSVP yes",
    },
    EventShortcut {
        id: EventShortcutId::Maybe,
        key: "m",
        aliases: &[],
        label: "m",
        text: "RSVP maybe",
    },
    EventShortcut {
        id: EventShortcutId::No,
        key: "n",
        aliases: &[],
        label: "n",
        text: "RSVP no",
    },
    EventShortcut {
        id: EventShortcutId::Hide,
        key: "i",
        aliases: &[],
        label: "i",
        text: "Hide invitation (no reply is sent)",
    },
    EventShortcut {
        id: EventShortcutId::Join,
        key: "enter",
        aliases: &[],
        label: "Enter",
        text: "Join meeting",
    },
    EventShortcut {
        id: EventShortcutId::Link,
        key: "l",
        aliases: &[],
        label: "l",
        text: "Copy a link to the event (Google)",
    },
];

pub fn grouped_shortcuts() -> Vec<(ShortcutGroup, Vec<&'static Shortcut>)> {
    ShortcutGroup::ALL
        .iter()
        .filter_map(|&group| {
            let items: Vec<&'static Shortcut> =
                SHORTCUTS.iter().filter(|s| s.group == group).collect();
            (!items.is_empty()).then_some((group, items))
        })
        .collect()
}

/// Resolves a keystroke across non-Latin layouts via physical `code`
/// (`KeyA`..`KeyZ`, `Digit0`..`Digit9`, `Numpad0`..`Numpad9`), matching `shortcuts.ts`.
pub fn shortcut_key_for(key: &str, code: &str) -> String {
    let k = key.to_lowercase();
    let mut chars = k.chars();
    let is_single_non_ascii = matches!(
        (chars.next(), chars.next()),
        (Some(ch), None) if !ch.is_ascii()
    );
    if !is_single_non_ascii {
        return k;
    }
    if let Some(letter) = code.strip_prefix("Key") {
        if letter.len() == 1 && letter.bytes().all(|b| b.is_ascii_uppercase()) {
            return letter.to_ascii_lowercase();
        }
    }
    if let Some(digit) = code.strip_prefix("Digit").or_else(|| code.strip_prefix("Numpad")) {
        if digit.len() == 1 && digit.bytes().all(|b| b.is_ascii_digit()) {
            return digit.to_string();
        }
    }
    k
}

pub fn match_shortcut(key: &str, code: &str) -> Option<&'static Shortcut> {
    let resolved = shortcut_key_for(key, code);
    SHORTCUTS
        .iter()
        .find(|s| s.key == resolved || s.aliases.contains(&resolved.as_str()))
}

pub fn match_event_shortcut(key: &str, code: &str) -> Option<&'static EventShortcut> {
    let resolved = shortcut_key_for(key, code);
    EVENT_SHORTCUTS
        .iter()
        .find(|s| s.key == resolved || s.aliases.contains(&resolved.as_str()))
}

// ---------------------------------------------------------------------------
// choicefocus.ts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceKeyAction {
    SubmitDefault,
    Move(isize),
    None,
}

pub fn resolve_choice_key(key: &str, is_radio: bool) -> ChoiceKeyAction {
    match key {
        "Enter" if is_radio => ChoiceKeyAction::SubmitDefault,
        "ArrowRight" | "ArrowDown" => ChoiceKeyAction::Move(1),
        "ArrowLeft" | "ArrowUp" => ChoiceKeyAction::Move(-1),
        _ => ChoiceKeyAction::None,
    }
}

pub fn cycle_choice_index(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    (current as isize + delta).rem_euclid(len as isize) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::commands::UiEvent;

    fn mk_event(id: i64, title: &str, start_ms: i64, end_ms: i64, is_all_day: bool) -> UiEvent {
        UiEvent {
            calendar_id: 1,
            all_day_dates: None,
            copies: vec![],
            id,
            title: title.into(),
            location: None,
            start_ms,
            end_ms,
            color: "#5b8def".into(),
            response: "accepted".into(),
            is_all_day,
            attendees: 0,
            recurring: false,
            conference: None,
            all_guests_declined: false,
            transparency: "opaque".into(),
            visibility: "default".into(),
        }
    }

    #[test]
    fn non_latin_layout_resolves_physical_key_and_latin_keeps_key() {
        assert_eq!(shortcut_key_for("h", "KeyH"), "h");
        assert_eq!(shortcut_key_for("H", "KeyH"), "h");
        assert_eq!(shortcut_key_for("۱", "Digit1"), "1");
        assert_eq!(shortcut_key_for("۵", "Digit5"), "5");
        assert_eq!(shortcut_key_for("х", "KeyH"), "h");
        assert_eq!(shortcut_key_for("Х", "KeyH"), "h");
        assert_eq!(shortcut_key_for("λ", "KeyL"), "l");
        // Dvorak keeps written key
        assert_eq!(shortcut_key_for("d", "KeyH"), "d");
        // Unknown code keeps written
        assert_eq!(shortcut_key_for("ж", "Semicolon"), "ж");
        assert_eq!(shortcut_key_for("€", "Digit5"), "5");
        assert_eq!(shortcut_key_for("ß", ""), "ß");
        assert_eq!(match_shortcut("х", "KeyH").map(|s| s.id), Some(ShortcutId::Prev));
        assert_eq!(match_event_shortcut("Enter", "Enter").map(|s| s.id), Some(EventShortcutId::Join));
    }

    #[test]
    fn keyboard_cursor_navigation_and_today_clock() {
        let day_ms = 86_400_000i64;
        let hour = 3_600_000i64;
        let mon = 1_700_000_000_000i64;
        let tue = mon + day_ms;
        let wed = mon + 2 * day_ms;
        let days = vec![
            ListDay {
                start_ms: mon,
                end_ms: tue,
                events: vec![
                    mk_event(1, "All-day", mon, tue, true),
                    mk_event(2, "Morning", mon + 9 * hour, mon + 10 * hour, false),
                    mk_event(3, "Afternoon", mon + 14 * hour, mon + 15 * hour, false),
                ],
            },
            ListDay {
                start_ms: tue,
                end_ms: wed,
                events: vec![mk_event(4, "Tuesday brief", tue + 11 * hour, tue + 12 * hour, false)],
            },
        ];

        let m1 = move_event(&days, day_cursor(mon), 1, None);
        assert_eq!(event_at_cursor(&days, m1.cursor).unwrap().title, "All-day");
        let m2 = move_event(&days, m1.cursor, 1, None);
        assert_eq!(event_at_cursor(&days, m2.cursor).unwrap().title, "Morning");

        // Late Monday skips elapsed timed events AND ignores all-day on initial today jump
        let late_mon = mon + 22 * hour;
        let late = move_event(&days, day_cursor(mon), 1, Some(late_mon));
        assert_eq!(late.cursor.day_start_ms, tue);
        assert_eq!(event_at_cursor(&days, late.cursor).unwrap().title, "Tuesday brief");

        // Edge overflow
        assert_eq!(move_day(&days, day_cursor(mon), -1).overflow, Some(-1));
        assert_eq!(move_event(&days, late.cursor, 1, None).overflow, Some(1));
    }

    #[test]
    fn grouped_shortcuts_and_choice_focus() {
        let grouped = grouped_shortcuts();
        assert_eq!(grouped.len(), 3);
        assert_eq!(resolve_choice_key("Enter", true), ChoiceKeyAction::SubmitDefault);
        assert_eq!(resolve_choice_key("ArrowRight", false), ChoiceKeyAction::Move(1));
        assert_eq!(cycle_choice_index(0, 3, -1), 2);
    }
}
