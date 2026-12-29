use std::collections::HashMap;

use jiff::tz::TimeZone;

use crate::backend::tasks::{TaskListVm, TaskVm};
use super::format::weather_date_key_in;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskChip {
    pub id: i64,
    pub summary: String,
    pub color: Option<String>,
    pub completed: bool,
    pub overdue: bool,
    pub can_write: bool,
    pub priority: i64,
    pub due_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeekTasks {
    pub row: HashMap<String, Vec<TaskChip>>,
    pub timed: HashMap<String, Vec<TaskChip>>,
}

pub fn task_chips_in(
    tasks: &[TaskVm],
    now_ms: i64,
    lists: &[TaskListVm],
    tz: &TimeZone,
) -> WeekTasks {
    let today = weather_date_key_in(now_ms, tz);
    let mut out = WeekTasks::default();
    for t in tasks {
        if t.completed || t.status == "cancelled" {
            continue;
        }
        let Some(due_ms) = t.due_ms else {
            continue;
        };
        let due_key = weather_date_key_in(due_ms, tz);
        let overdue = due_key < today;
        let color = t.color.clone().or_else(|| {
            lists
                .iter()
                .find(|l| l.calendar_id == t.calendar_id)
                .and_then(|l| l.color.clone())
        });
        let chip = TaskChip {
            id: t.id,
            summary: t.summary.clone(),
            color,
            completed: false,
            overdue,
            can_write: t.can_write,
            priority: t.priority,
            due_ms,
        };
        if overdue {
            out.row.entry(today.clone()).or_default().push(chip);
        } else if t.due_all_day {
            out.row.entry(due_key).or_default().push(chip);
        } else {
            out.timed.entry(due_key).or_default().push(chip);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_task(id: i64, due_ms: Option<i64>) -> TaskVm {
        TaskVm {
            id,
            calendar_id: 1,
            summary: format!("T{id}"),
            notes: None,
            due_ms,
            due_all_day: true,
            completed: false,
            completed_ms: None,
            status: "needs-action".into(),
            calendar: "Work".into(),
            color: Some("#2dd4bf".into()),
            priority: 0,
            can_write: true,
            repeats: false,
        }
    }

    #[test]
    fn task_chips_places_overdue_timed_and_skips_completed_and_cancelled() {
        let utc = TimeZone::UTC;
        let ms = |d: i8, h: i8| {
            jiff::civil::date(2026, 9, d)
                .at(h, 0, 0, 0)
                .to_zoned(utc.clone())
                .unwrap()
                .timestamp()
                .as_millisecond()
        };
        let now = ms(9, 10);
        let lists = vec![TaskListVm {
            calendar_id: 9,
            name: "Personal".into(),
            color: Some("#7aa2f7".into()),
            local: false,
        }];
        let mut t_overdue = mk_task(1, Some(ms(4, 15)));
        t_overdue.due_all_day = false;
        let mut t_timed = mk_task(2, Some(ms(11, 15)));
        t_timed.due_all_day = false;
        t_timed.priority = 7;
        let mut t_done = mk_task(3, Some(ms(11, 9)));
        t_done.completed = true;
        let mut t_cancelled = mk_task(4, Some(ms(11, 9)));
        t_cancelled.status = "cancelled".into();
        let mut t_list_col = mk_task(5, Some(ms(11, 9)));
        t_list_col.calendar_id = 9;
        t_list_col.color = None;

        let out = task_chips_in(&[t_overdue, t_timed, t_done, t_cancelled, t_list_col], now, &lists, &utc);
        assert_eq!(out.row.get("2026-09-09").unwrap().len(), 1);
        assert!(out.row.get("2026-09-09").unwrap()[0].overdue);
        assert_eq!(out.timed.get("2026-09-11").unwrap()[0].priority, 7);
        assert_eq!(out.row.get("2026-09-11").unwrap().len(), 1);
        assert_eq!(out.row.get("2026-09-11").unwrap()[0].color.as_deref(), Some("#7aa2f7"));
    }
}
