use std::collections::{HashMap, HashSet};

use crate::backend::upcoming::{FeedEvent, FeedPanel};

pub const PER_DAY_CAP: usize = 6;
pub const DEFAULT_MEETING_FORMAT: &str = "{title} @ {time}  {countdown}";
const DAY_MS: i64 = 86_400_000;

pub fn progress(event: &FeedEvent, now_ms: i64) -> f64 {
    let span = (event.end_ms - event.start_ms).max(1) as f64;
    ((now_ms - event.start_ms) as f64 / span).clamp(0.0, 1.0)
}

pub fn joinable(events: &[FeedEvent], now_ms: i64, minutes: u32) -> Option<&FeedEvent> {
    let lead_ms = (minutes.min(60) as i64) * 60_000;
    let mut candidates: Vec<&FeedEvent> = events
        .iter()
        .filter(|e| {
            !e.all_day
                && e.end_ms > now_ms
                && e.start_ms <= now_ms + lead_ms
                && e.conference.as_deref().is_some_and(|c| {
                    let lower = c.to_ascii_lowercase();
                    lower.starts_with("http://") || lower.starts_with("https://")
                })
        })
        .collect();
    candidates.sort_by(|a, b| {
        let a_next = a.start_ms > now_ms;
        let b_next = b.start_ms > now_ms;
        b_next
            .cmp(&a_next)
            .then_with(|| if a_next { a.start_ms.cmp(&b.start_ms) } else { b.start_ms.cmp(&a.start_ms) })
    });
    candidates.into_iter().next()
}

pub fn within_label_horizon(event: Option<&FeedEvent>, now_ms: i64, hours: Option<u32>) -> bool {
    let Some(ev) = event else {
        return false;
    };
    hours.is_none_or(|h| ev.start_ms - now_ms <= (h as i64) * 3_600_000)
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimelineBlock {
    pub event: FeedEvent,
    pub start: i64,
    pub end: i64,
    pub lane: usize,
    pub lanes: usize,
    pub top: f64,
    pub height: f64,
}

pub fn layout(
    events: &[FeedEvent],
    start: i64,
    end: i64,
    minimum_duration_ms: i64,
) -> Vec<TimelineBlock> {
    if end <= start {
        return Vec::new();
    }
    let minimum = minimum_duration_ms.max(0).min(end - start);
    let mut rows: Vec<TimelineBlock> = events
        .iter()
        .filter(|e| !e.all_day && e.start_ms < end && e.end_ms > start)
        .map(|event| {
            let top = event.start_ms.max(start).min(end - minimum);
            let block_end = event.end_ms.max(top + minimum).min(end);
            TimelineBlock {
                event: event.clone(),
                start: top,
                end: block_end,
                lane: 0,
                lanes: 1,
                top: (top - start) as f64 / (end - start) as f64,
                height: (block_end - top) as f64 / (end - start) as f64,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.end.cmp(&b.end)));

    let mut cluster: Vec<usize> = Vec::new();
    let mut ends: Vec<i64> = Vec::new();
    let mut cluster_end = i64::MIN;

    for i in 0..rows.len() {
        if rows[i].start >= cluster_end {
            let lane_count = ends.len();
            for c in cluster.drain(..) {
                rows[c].lanes = lane_count;
            }
            ends.clear();
        }
        let lane = if let Some(l) = ends.iter().position(|&e| e <= rows[i].start) {
            ends[l] = rows[i].end;
            l
        } else {
            ends.push(rows[i].end);
            ends.len() - 1
        };
        rows[i].lane = lane;
        cluster_end = cluster_end.max(rows[i].end);
        cluster.push(i);
    }
    let lane_count = ends.len();
    for c in cluster {
        rows[c].lanes = lane_count;
    }

    rows
}

pub fn unique_all_day(events: &[FeedEvent]) -> Vec<FeedEvent> {
    let mut seen: HashSet<(String, i64, i64)> = HashSet::new();
    events
        .iter()
        .filter(|event| {
            let Some(title) = event.title.as_ref().filter(|t| !t.is_empty()) else {
                return true;
            };
            if !event.all_day {
                return true;
            }
            seen.insert((title.clone(), event.start_ms, event.end_ms))
        })
        .cloned()
        .collect()
}

pub fn current_clock(ms: i64, format_12h: bool, offset_seconds: i32) -> String {
    let shifted = ms + i64::from(offset_seconds) * 1000;
    let secs_of_day = shifted.div_euclid(1000).rem_euclid(86_400);
    let h = (secs_of_day / 3600) as u8;
    let m = ((secs_of_day % 3600) / 60) as u8;
    if format_12h {
        let dial = if h.is_multiple_of(12) { 12 } else { h % 12 };
        let ampm = if h < 12 { "am" } else { "pm" };
        format!("{dial}:{m:02}{ampm}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

pub fn countdown_duration(minutes: i64) -> String {
    if minutes < 60 {
        format!("{minutes}m")
    } else {
        let hours = minutes / 60;
        let rem = minutes % 60;
        if rem == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h {rem}m")
        }
    }
}

pub fn meeting_label(template: &str, values: &HashMap<&str, &str>) -> String {
    let tpl = if template.is_empty() {
        DEFAULT_MEETING_FORMAT
    } else {
        template
    };
    let mut out = String::new();
    let mut i = 0;
    while i < tpl.len() {
        if tpl.as_bytes()[i] == b'{' {
            if let Some(close_rel) = tpl[i + 1..].find('}') {
                let key = &tpl[i + 1..i + 1 + close_rel];
                if !key.contains('{') {
                    if let Some(val) = values.get(key) {
                        let clipped: String = val.chars().take(256).collect();
                        out.push_str(&clipped);
                    } else {
                        out.push_str(&tpl[i..i + 1 + close_rel + 1]);
                    }
                    i += 1 + close_rel + 1;
                    continue;
                }
            }
        }
        let ch = tpl[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out.chars().take(256).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum AgendaSectionKind {
    Rows,
    Folded { count: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgendaSection {
    pub title: String,
    pub kind: AgendaSectionKind,
    pub rows: Vec<FeedEvent>,
    pub more: usize,
    pub anchor_ms: i64,
}

pub fn agenda_sections(
    panel: &FeedPanel,
    now_ms: i64,
    earlier_open: bool,
    deduplicate_all_day: bool,
) -> Vec<AgendaSection> {
    if panel.agenda_days.is_empty() && panel.events.is_empty() {
        return Vec::new();
    }
    let days: Vec<(&str, &[FeedEvent])> = if !panel.agenda_days.is_empty() {
        panel
            .agenda_days
            .iter()
            .map(|d| (d.date_label.as_str(), d.events.as_slice()))
            .collect()
    } else {
        vec![("", panel.events.as_slice())]
    };
    let per_day = if panel.per_day > 0 {
        panel.per_day as usize
    } else {
        PER_DAY_CAP
    };
    let earlier_off = panel.earlier == "off";
    let tomorrow_on = panel.tomorrow;
    let ahead = (panel.days_ahead as usize).min(6);
    let base = panel.day_start_ms;
    let anchor = |d: usize| base + (d as i64) * DAY_MS + DAY_MS / 2;
    let list_of = |d: usize| -> Vec<FeedEvent> {
        let evs = days[d].1;
        if deduplicate_all_day {
            unique_all_day(evs)
        } else {
            evs.to_vec()
        }
    };
    let day_title = |d: usize| -> String {
        if d == 1 {
            "TOMORROW".into()
        } else {
            days[d].0.to_string()
        }
    };
    let day_section = |d: usize| -> Option<AgendaSection> {
        let ev = list_of(d);
        if ev.is_empty() {
            return None;
        }
        let more = ev.len().saturating_sub(per_day);
        Some(AgendaSection {
            title: day_title(d),
            kind: AgendaSectionKind::Rows,
            rows: ev.into_iter().take(per_day).collect(),
            more,
            anchor_ms: anchor(d),
        })
    };

    let today = list_of(0);
    let mut out = Vec::new();
    let all_day: Vec<FeedEvent> = today.iter().filter(|e| e.all_day).cloned().collect();
    if !all_day.is_empty() {
        out.push(AgendaSection {
            title: "ALL DAY".into(),
            kind: AgendaSectionKind::Rows,
            rows: all_day,
            more: 0,
            anchor_ms: anchor(0),
        });
    }
    let earlier: Vec<FeedEvent> = today
        .iter()
        .filter(|e| !e.all_day && e.end_ms <= now_ms)
        .cloned()
        .collect();
    if !earlier.is_empty() && !earlier_off {
        if earlier_open {
            out.push(AgendaSection {
                title: "EARLIER TODAY".into(),
                kind: AgendaSectionKind::Rows,
                rows: earlier,
                more: 0,
                anchor_ms: anchor(0),
            });
        } else {
            out.push(AgendaSection {
                title: "EARLIER TODAY".into(),
                kind: AgendaSectionKind::Folded { count: earlier.len() },
                rows: Vec::new(),
                more: 0,
                anchor_ms: anchor(0),
            });
        }
    }
    let ongoing: Vec<FeedEvent> = today
        .iter()
        .filter(|e| !e.all_day && e.start_ms <= now_ms && e.end_ms > now_ms)
        .cloned()
        .collect();
    let upcoming: Vec<FeedEvent> = today
        .iter()
        .filter(|e| !e.all_day && e.start_ms > now_ms)
        .cloned()
        .collect();
    if !ongoing.is_empty() {
        out.push(AgendaSection {
            title: "ONGOING".into(),
            kind: AgendaSectionKind::Rows,
            rows: ongoing.clone(),
            more: 0,
            anchor_ms: anchor(0),
        });
    }
    if !upcoming.is_empty() {
        out.push(AgendaSection {
            title: "UPCOMING".into(),
            kind: AgendaSectionKind::Rows,
            rows: upcoming.clone(),
            more: 0,
            anchor_ms: anchor(0),
        });
    }

    let mut replaced: Option<usize> = None;
    if ongoing.is_empty() && upcoming.is_empty() {
        for d in 1..days.len() {
            if let Some(sec) = day_section(d) {
                out.push(sec);
                replaced = Some(d);
                break;
            }
        }
    }
    let mut wanted = Vec::new();
    if tomorrow_on {
        wanted.push(1usize);
    }
    for d in 2..=(1 + ahead) {
        wanted.push(d);
    }
    for d in wanted {
        if replaced == Some(d) || d >= days.len() {
            continue;
        }
        if let Some(sec) = day_section(d) {
            out.push(sec);
        }
    }
    out
}

pub fn visible_range(panel: &FeedPanel) -> (i64, i64) {
    if panel.visible_start_ms >= panel.day_start_ms
        && panel.visible_end_ms <= panel.day_end_ms
        && panel.visible_start_ms < panel.visible_end_ms
    {
        (panel.visible_start_ms, panel.visible_end_ms)
    } else {
        (panel.day_start_ms, panel.day_end_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::settings::{DateFormat, TimeFormat};
    use crate::backend::upcoming::FeedAgendaDay;

    fn fev(title: &str, start_ms: i64, end_ms: i64, all_day: bool, conf: Option<&str>) -> FeedEvent {
        FeedEvent {
            title: Some(title.into()),
            start_ms,
            end_ms,
            all_day,
            tz: "UTC".into(),
            location: None,
            attendees: 0,
            response: None,
            conference: conf.map(str::to_string),
            colors: vec![],
            color: Some("#5b8def".into()),
            calendar: Some("Work".into()),
        }
    }

    #[test]
    fn timeline_layout_joinable_and_agenda_sections() {
        let e1 = fev("Past", 1000, 2000, false, None);
        let e2 = fev("Now", 2500, 5000, false, Some("https://meet.google.com/a-b-c"));
        let e3 = fev("Soon", 4000, 6000, false, Some("https://zoom.us/j/123"));
        assert_eq!(joinable(&[e1.clone(), e2.clone(), e3.clone()], 3000, 15).unwrap().title.as_deref(), Some("Soon"));
        assert!((progress(&e2, 3750) - 0.5).abs() < 1e-6);

        let blocks = layout(&[e2.clone(), e3.clone()], 0, 10_000, 500);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].lanes, 2);
        assert_eq!(blocks[1].lanes, 2);

        let panel = FeedPanel {
            agenda_days: vec![
                FeedAgendaDay {
                    date_label: "TODAY".into(),
                    events: vec![e1.clone()],
                },
                FeedAgendaDay {
                    date_label: "FRIDAY".into(),
                    events: vec![],
                },
                FeedAgendaDay {
                    date_label: "MONDAY".into(),
                    events: vec![e3.clone()],
                },
            ],
            truncated: false,
            visible_start_ms: 0,
            visible_end_ms: DAY_MS,
            day_start_ms: 0,
            day_end_ms: DAY_MS,
            date: "2026-09-07".into(),
            date_label: "Mon".into(),
            utc_offset_seconds: 0,
            date_format: DateFormat::Iso,
            clocks: HashMap::new(),
            hours: vec![],
            timezone: "UTC".into(),
            time_format: TimeFormat::H24,
            day_view: false,
            label: true,
            label_format: DEFAULT_MEETING_FORMAT.into(),
            join_minutes: 5,
            label_hours: 24,
            earlier: "folded".into(),
            tomorrow: false,
            days_ahead: 0,
            per_day: 6,
            events: vec![],
        };
        let secs = agenda_sections(&panel, 3000, false, true);
        assert_eq!(secs[0].title, "EARLIER TODAY");
        assert!(matches!(secs[0].kind, AgendaSectionKind::Folded { count: 1 }));
        assert_eq!(secs[1].title, "MONDAY");

        assert_eq!(current_clock(0, true, 0), "12:00am");
        assert_eq!(current_clock(13 * 3_600_000, false, 0), "13:00");
        assert_eq!(countdown_duration(95), "1h 35m");
    }
}
