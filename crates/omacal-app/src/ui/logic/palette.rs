use std::collections::HashMap;

use omacal_store::CalendarRow;
use crate::backend::settings::CalendarGroup;

use super::filmstrip::listable;
use super::format::group_chord_label;
use super::keyboardnav::{mod_label, PaletteRule, ShortcutGroup, ShortcutId, SHORTCUTS};
use super::views::View;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteGroup {
    Views,
    GettingAround,
    DoingThings,
    Calendars,
}

impl PaletteGroup {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Views => "Views",
            Self::GettingAround => "Getting around",
            Self::DoingThings => "Doing things",
            Self::Calendars => "Calendars",
        }
    }
}

impl From<ShortcutGroup> for PaletteGroup {
    fn from(g: ShortcutGroup) -> Self {
        match g {
            ShortcutGroup::Views => Self::Views,
            ShortcutGroup::GettingAround => Self::GettingAround,
            ShortcutGroup::DoingThings => Self::DoingThings,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    Shortcut(ShortcutId),
    Settings,
    CalendarGroup(usize),
    Calendars,
    Calendar(i64),
    AddCalendar { account_id: i64, address: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteRow {
    pub id: String,
    pub group: PaletteGroup,
    pub text: String,
    pub label: Option<String>,
    pub keywords: Vec<String>,
    pub action: PaletteAction,
}

pub struct PaletteContext<'a> {
    pub view: View,
    pub event_selected: bool,
    pub calendar_groups: &'a [CalendarGroup],
    pub calendars: &'a [CalendarRow],
}

fn shortcut_keywords(id: ShortcutId) -> &'static [&'static str] {
    match id {
        ShortcutId::BigYear => &["ribbon"],
        ShortcutId::Prev => &["previous"],
        ShortcutId::Next => &["next"],
        ShortcutId::Today => &["today", "now", "jump"],
        ShortcutId::Search => &["find"],
        ShortcutId::OpenSelected => &["details", "inspect"],
        ShortcutId::DeleteSelected => &["remove"],
        ShortcutId::Create => &["create", "add", "meeting"],
        ShortcutId::QuickCreate => &["create", "event"],
        ShortcutId::List => &["toggle", "agenda", "filmstrip"],
        ShortcutId::Tasks => &["todo", "todos", "checklist", "toggle"],
        ShortcutId::Fullscreen => &["fullscreen", "maximize"],
        ShortcutId::About => &["version"],
        ShortcutId::Help => &["This list", "help", "keys"],
        _ => &[],
    }
}

fn shortcut_text_for_palette(id: ShortcutId, raw_text: &'static str) -> &'static str {
    if id == ShortcutId::Help {
        "Keyboard shortcuts"
    } else {
        raw_text
    }
}

pub fn build_palette_rows(ctx: &PaletteContext<'_>) -> Vec<PaletteRow> {
    let mut rows = Vec::new();
    for s in SHORTCUTS {
        match s.palette_rule {
            PaletteRule::Never => continue,
            PaletteRule::Listable if !listable(ctx.view.as_str()) => continue,
            PaletteRule::EventSelected if !ctx.event_selected => continue,
            _ => {}
        }
        rows.push(PaletteRow {
            id: format!("shortcut:{:?}", s.id),
            group: s.group.into(),
            text: shortcut_text_for_palette(s.id, s.text).to_string(),
            label: Some(s.label.to_string()),
            keywords: shortcut_keywords(s.id)
                .iter()
                .map(|k| (*k).to_string())
                .collect(),
            action: PaletteAction::Shortcut(s.id),
        });
    }

    rows.push(PaletteRow {
        id: "chord:settings".into(),
        group: PaletteGroup::DoingThings,
        text: "Settings".into(),
        label: Some(format!("{} ,", mod_label())),
        keywords: vec!["preferences".into(), "options".into(), "accounts".into()],
        action: PaletteAction::Settings,
    });

    if ctx.calendars.iter().any(|c| c.sync_enabled) {
        rows.push(PaletteRow {
            id: "calendars".into(),
            group: PaletteGroup::Calendars,
            text: "Show or hide a calendar…".into(),
            label: None,
            keywords: vec!["toggle".into(), "visible".into()],
            action: PaletteAction::Calendars,
        });
    }

    for (index, g) in ctx.calendar_groups.iter().enumerate() {
        rows.push(PaletteRow {
            id: format!("group:{index}"),
            group: PaletteGroup::Calendars,
            text: format!("Calendar group: {}", g.name),
            label: group_chord_label(index),
            keywords: vec!["show".into(), "filter".into()],
            action: PaletteAction::CalendarGroup(index),
        });
    }

    rows
}

pub fn build_calendar_rows(calendars: &[CalendarRow]) -> Vec<PaletteRow> {
    let listed: Vec<&CalendarRow> = calendars.iter().filter(|c| c.sync_enabled).collect();
    let mut held: HashMap<&str, usize> = HashMap::new();
    for c in &listed {
        *held.entry(c.summary.as_str()).or_insert(0) += 1;
    }

    listed
        .into_iter()
        .map(|c| {
            let shared = held.get(c.summary.as_str()).copied().unwrap_or(0) > 1
                && !c.account_email.is_empty();
            let name = if shared {
                format!("{} ({})", c.summary, c.account_email)
            } else {
                c.summary.clone()
            };
            let mut keywords = Vec::new();
            if !c.account_email.is_empty() {
                keywords.push(c.account_email.clone());
            }
            if !c.provider_summary.is_empty() {
                keywords.push(c.provider_summary.clone());
            }
            PaletteRow {
                id: format!("calendar:{}", c.id),
                group: PaletteGroup::Calendars,
                text: format!(
                    "{} calendar: {name}",
                    if c.selected { "Hide" } else { "Show" }
                ),
                label: None,
                keywords,
                action: PaletteAction::Calendar(c.id),
            }
        })
        .collect()
}

fn fold_latin_char(ch: char, out: &mut String) {
    match ch {
        'ß' => out.push_str("ss"),
        'æ' | 'Æ' => out.push_str("ae"),
        'œ' | 'Œ' => out.push_str("oe"),
        'ø' | 'Ø' => out.push('o'),
        'ł' | 'Ł' => out.push('l'),
        'đ' | 'Đ' | 'ð' | 'Ð' => out.push('d'),
        'þ' | 'Þ' => out.push_str("th"),
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą'
        | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ă' | 'Ą' => out.push('a'),
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' | 'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => out.push('c'),
        'ď' | 'Ď' => out.push('d'),
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě'
        | 'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => out.push('e'),
        'ĝ' | 'ğ' | 'ġ' | 'ģ' | 'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => out.push('g'),
        'ĥ' | 'ħ' | 'Ĥ' | 'Ħ' => out.push('h'),
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı'
        | 'Ì' | 'Í' | 'Î' | 'Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => out.push('i'),
        'ĵ' | 'Ĵ' => out.push('j'),
        'ķ' | 'Ķ' => out.push('k'),
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'Ĺ' | 'Ļ' | 'Ľ' | 'Ŀ' => out.push('l'),
        'ñ' | 'ń' | 'ņ' | 'ň' | 'Ñ' | 'Ń' | 'Ņ' | 'Ň' => out.push('n'),
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő'
        | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ō' | 'Ŏ' | 'Ő' => out.push('o'),
        'ŕ' | 'ŗ' | 'ř' | 'Ŕ' | 'Ŗ' | 'Ř' => out.push('r'),
        'ś' | 'ŝ' | 'ş' | 'š' | 'Ś' | 'Ŝ' | 'Ş' | 'Š' => out.push('s'),
        'ţ' | 'ť' | 'ŧ' | 'Ţ' | 'Ť' | 'Ŧ' => out.push('t'),
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų'
        | 'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => out.push('u'),
        'ŵ' | 'Ŵ' => out.push('w'),
        'ý' | 'ÿ' | 'ŷ' | 'Ý' | 'Ÿ' | 'Ŷ' => out.push('y'),
        'ź' | 'ż' | 'ž' | 'Ź' | 'Ż' | 'Ž' => out.push('z'),
        // Skip combining diacritical marks (U+0300..=U+036F)
        '\u{0300}'..='\u{036F}' => {}
        other => {
            for lc in other.to_lowercase() {
                out.push(lc);
            }
        }
    }
}

/// Lowercases and folds diacritics/special Latin characters so e.g.
/// "equipe" matches "Équipe" and "strasse" matches "Straße".
pub fn fold_palette_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        fold_latin_char(ch, &mut out);
    }
    out
}

fn has_word_prefix(field: &str, token: &str) -> bool {
    if token.is_empty() {
        return true;
    }
    let mut from = 0;
    while from <= field.len() {
        let Some(rel) = field[from..].find(token) else {
            return false;
        };
        let idx = from + rel;
        let prev_is_alnum = field[..idx]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
        if idx == 0 || !prev_is_alnum {
            return true;
        }
        let step = field[idx..].chars().next().map_or(1, char::len_utf8);
        from = idx + step;
    }
    false
}

pub fn filter_palette_rows(rows: &[PaletteRow], query: &str) -> Vec<PaletteRow> {
    let folded = fold_palette_text(query);
    let trimmed = folded.trim();
    if trimmed.is_empty() {
        return rows.to_vec();
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let mut hits: Vec<(u8, usize, &PaletteRow)> = Vec::new();

    for (index, row) in rows.iter().enumerate() {
        let mut fields = Vec::with_capacity(2 + row.keywords.len());
        fields.push(fold_palette_text(&row.text));
        fields.push(fold_palette_text(row.group.label()));
        for kw in &row.keywords {
            fields.push(fold_palette_text(kw));
        }

        let mut all_word_prefix = true;
        let mut matched_all = true;
        for &token in &tokens {
            if fields.iter().any(|f| has_word_prefix(f, token)) {
                continue;
            }
            if fields.iter().any(|f| f.contains(token)) {
                all_word_prefix = false;
                continue;
            }
            matched_all = false;
            break;
        }
        if matched_all {
            hits.push((if all_word_prefix { 0 } else { 1 }, index, row));
        }
    }

    hits.sort_by_key(|&(rank, index, _)| (rank, index));
    hits.into_iter().map(|(_, _, r)| r.clone()).collect()
}

fn is_calendar_address(s: &str) -> bool {
    let Some((local, host)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !host.contains('@')
        && !s.chars().any(char::is_whitespace)
        && host
            .split_once('.')
            .is_some_and(|(label, rest)| !label.is_empty() && !rest.is_empty())
}

fn google_accounts(calendars: &[CalendarRow]) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = Vec::new();
    for c in calendars {
        if c.provider == "google" && !out.iter().any(|(id, _)| *id == c.account_id) {
            out.push((c.account_id, c.account_email.clone()));
        }
    }
    out
}

pub fn can_add_calendar(calendars: &[CalendarRow]) -> bool {
    !google_accounts(calendars).is_empty()
}

pub fn build_add_calendar_rows(calendars: &[CalendarRow], typed: &str) -> Vec<PaletteRow> {
    let address = typed.trim();
    if !is_calendar_address(address) {
        return Vec::new();
    }
    let accounts = google_accounts(calendars);
    let total_accounts = accounts.len();
    fn domain_of(email: &str) -> &str {
        email.rsplit_once('@').map_or("", |(_, d)| d)
    }
    let target_domain = domain_of(address);
    let listed_on = |account_id: i64| {
        calendars.iter().any(|c| {
            c.account_id == account_id
                && c.sync_enabled
                && if !c.provider_summary.is_empty() {
                    c.provider_summary.eq_ignore_ascii_case(address)
                } else {
                    c.summary.eq_ignore_ascii_case(address)
                }
        })
    };

    let mut filtered: Vec<(u8, usize, (i64, String))> = accounts
        .into_iter()
        .enumerate()
        .filter(|(_, (id, _))| !listed_on(*id))
        .map(|(idx, acc)| {
            let dist = if domain_of(&acc.1).eq_ignore_ascii_case(target_domain) {
                0
            } else {
                1
            };
            (dist, idx, acc)
        })
        .collect();
    filtered.sort_by_key(|&(dist, idx, _)| (dist, idx));

    filtered
        .into_iter()
        .map(|(_, _, (id, email))| PaletteRow {
            id: format!("add-calendar:{id}"),
            group: PaletteGroup::Calendars,
            text: if total_accounts > 1 {
                format!("Add calendar: {address} (on {email})")
            } else {
                format!("Add calendar: {address}")
            },
            label: None,
            keywords: Vec::new(),
            action: PaletteAction::AddCalendar {
                account_id: id,
                address: address.to_string(),
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cal(id: i64, account_id: i64, email: &str, summary: &str, provider: &str) -> CalendarRow {
        CalendarRow {
            id,
            account_id,
            account_email: email.into(),
            summary: summary.into(),
            provider_summary: summary.into(),
            label_override: None,
            color_hex: None,
            color_override: None,
            selected: true,
            sync_enabled: true,
            is_primary: id == 1,
            access_role: "owner".into(),
            supports_events: true,
            provider: provider.into(),
        }
    }

    #[test]
    fn palette_accent_folding_and_prefix_ranking() {
        assert_eq!(fold_palette_text("Équipe Straße"), "equipe strasse");
        let rows = vec![
            PaletteRow {
                id: "mid".into(),
                group: PaletteGroup::Calendars,
                text: "Hide calendar: Archive".into(),
                label: None,
                keywords: vec![],
                action: PaletteAction::Calendar(1),
            },
            PaletteRow {
                id: "pref".into(),
                group: PaletteGroup::Calendars,
                text: "Show calendar: Équipe".into(),
                label: None,
                keywords: vec![],
                action: PaletteAction::Calendar(2),
            },
        ];
        let hits = filter_palette_rows(&rows, "equipe");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "pref");

        // Prefix match ranks ahead of mid-word match
        let hits2 = filter_palette_rows(&rows, "chi");
        assert_eq!(hits2.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["mid"]);

        let _rows2 = [
            PaletteRow {
                id: "mid".into(),
                group: PaletteGroup::DoingThings,
                text: "Re-sync".into(),
                label: None,
                keywords: vec![],
                action: PaletteAction::Settings,
            },
            PaletteRow {
                id: "pref".into(),
                group: PaletteGroup::DoingThings,
                text: "Sync now".into(),
                label: None,
                keywords: vec![],
                action: PaletteAction::Settings,
            },
        ];
        // "sy" is word prefix of both "Re-sync" (after '-') and "Sync", wait — test "yn" vs "sy"
        let r3 = vec![
            PaletteRow {
                id: "mid".into(),
                group: PaletteGroup::DoingThings,
                text: "Asymmetry".into(),
                label: None,
                keywords: vec![],
                action: PaletteAction::Settings,
            },
            PaletteRow {
                id: "pref".into(),
                group: PaletteGroup::DoingThings,
                text: "Sync".into(),
                label: None,
                keywords: vec![],
                action: PaletteAction::Settings,
            },
        ];
        let ranked = filter_palette_rows(&r3, "sy");
        assert_eq!(ranked.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["pref", "mid"]);
    }

    #[test]
    fn palette_context_and_add_calendar_domain_sorting() {
        let cals = vec![
            cal(1, 10, "me@gmail.com", "Personal", "google"),
            cal(2, 20, "me@corp.com", "Work", "google"),
            cal(3, 30, "me@icloud.com", "Home", "caldav"),
        ];
        let groups = vec![CalendarGroup {
            name: "Focus".into(),
            calendar_ids: vec![1],
        }];
        let base = build_palette_rows(&PaletteContext {
            view: View::Year,
            event_selected: false,
            calendar_groups: &groups,
            calendars: &cals,
        });
        assert!(!base.iter().any(|r| r.id == "shortcut:List"));
        assert!(!base.iter().any(|r| r.id == "shortcut:OpenSelected"));
        assert!(base.iter().any(|r| r.id == "calendars"));
        assert!(base.iter().any(|r| r.id == "group:0"));

        assert!(can_add_calendar(&cals));
        let add = build_add_calendar_rows(&cals, "colleague@corp.com");
        assert_eq!(add.len(), 2);
        assert_eq!(
            add[0].action,
            PaletteAction::AddCalendar {
                account_id: 20,
                address: "colleague@corp.com".into(),
            }
        );
    }
}
