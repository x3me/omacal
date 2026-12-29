use crate::backend::commands::{MonthPayload, UiEvent, WeekPayload};
use omacal_core::Lane;

pub const LISTABLE_VIEWS: [&str; 3] = ["day", "week", "month"];
pub const MONTH_GRID_TIMED_LIMIT: usize = 3;
pub const NOW_VIEWPORT_FRACTION: f64 = 0.45;

pub fn listable(view: &str) -> bool {
    LISTABLE_VIEWS.contains(&view)
}

#[derive(Debug, Clone)]
pub struct ListDay {
    pub start_ms: i64,
    pub end_ms: i64,
    pub events: Vec<UiEvent>,
}

fn all_day_by_column(lanes: &[Lane], events: &[UiEvent], columns: usize) -> Vec<Vec<UiEvent>> {
    let mut by_col = vec![Vec::new(); columns];
    for lane in lanes {
        let Some(ev) = events.get(lane.idx) else {
            continue;
        };
        let start = usize::from(lane.start_col);
        let end = usize::from(lane.end_col).min(columns.saturating_sub(1));
        if start <= end && start < columns {
            for col in &mut by_col[start..=end] {
                col.push(ev.clone());
            }
        }
    }
    by_col
}

fn rows_for_day(mut all_day: Vec<UiEvent>, timed: &[UiEvent]) -> Vec<UiEvent> {
    let mut sorted_timed = timed.to_vec();
    sorted_timed.sort_by_key(|e| e.start_ms);
    all_day.extend(sorted_timed);
    all_day
}

pub fn all_days_from_week(week: &WeekPayload) -> Vec<ListDay> {
    let all_day = all_day_by_column(&week.all_day, &week.all_day_events, week.days.len());
    week.days
        .iter()
        .zip(all_day)
        .map(|(d, ad)| ListDay {
            start_ms: d.start_ms,
            end_ms: d.end_ms,
            events: rows_for_day(ad, &d.events),
        })
        .collect()
}

pub fn days_from_week(week: &WeekPayload) -> Vec<ListDay> {
    all_days_from_week(week)
        .into_iter()
        .filter(|d| !d.events.is_empty())
        .collect()
}

pub fn all_days_from_month(month: &MonthPayload) -> Vec<ListDay> {
    let mut out = Vec::new();
    for row in &month.rows {
        let all_day = all_day_by_column(&row.bars, &row.bar_events, row.cells.len());
        for (cell, ad) in row.cells.iter().zip(all_day) {
            out.push(ListDay {
                start_ms: cell.start_ms,
                end_ms: cell.end_ms,
                events: rows_for_day(ad, &cell.timed),
            });
        }
    }
    out
}

pub fn days_from_month(month: &MonthPayload) -> Vec<ListDay> {
    all_days_from_month(month)
        .into_iter()
        .filter(|d| !d.events.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::commands::DayColumn;

    fn mk_event(id: i64, start_ms: i64, is_all_day: bool) -> UiEvent {
        UiEvent {
            calendar_id: 1,
            all_day_dates: None,
            copies: vec![],
            id,
            title: format!("E{id}"),
            location: None,
            start_ms,
            end_ms: start_ms + 3_600_000,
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
    fn filmstrip_orders_all_day_first_and_sorts_timed_and_skips_empty_days() {
        let week = WeekPayload {
            days: vec![
                DayColumn {
                    start_ms: 0,
                    end_ms: 86_400_000,
                    events: vec![mk_event(2, 2000, false), mk_event(1, 1000, false)],
                    placed: vec![],
                },
                DayColumn {
                    start_ms: 86_400_000,
                    end_ms: 2 * 86_400_000,
                    events: vec![],
                    placed: vec![],
                },
            ],
            all_day: vec![Lane {
                idx: 0,
                lane: 0,
                start_col: 0,
                end_col: 1,
                cont_left: false,
                cont_right: false,
            }],
            all_day_events: vec![mk_event(10, 0, true)],
            overflow: vec![],
        };

        let all = all_days_from_week(&week);
        assert_eq!(all.len(), 2);
        assert_eq!(
            all[0].events.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![10, 1, 2]
        );
        assert_eq!(
            all[1].events.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![10]
        );

        let non_empty = days_from_week(&week);
        assert_eq!(non_empty.len(), 2);
    }
}
