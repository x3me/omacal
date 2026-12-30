use std::collections::HashSet;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::backend::settings::{Setting, TaskSort};
use crate::backend::tasks::{TaskListVm, TaskVm};
use crate::ui::components::{
    Button, ButtonSize, ButtonVariant, Checkbox, DateField, Select, SelectOption, TextArea,
    TextInput, TimeField,
};
use crate::ui::logic::drag::began_drag;
use crate::ui::logic::taskdates::{
    clamp_tasks_width, date_input_value_in, done_label_in, done_today_in, due_from_inputs_in,
    due_label_in, is_overdue_in, priority_label, priority_option, quick_due_in, sorted_task_refs,
    time_input_value_in, today_start_ms_in, when_of_in, QuickDueKind, PRIORITY_CHOICES,
    STATUS_CHOICES, TASKS_WIDTH_DEFAULT, TASKS_WIDTH_MAX, TASKS_WIDTH_MIN, WHEN_ORDER,
};
use crate::ui::state::CalendarStore;
use crate::ui::theme_gpui::{parse_hex_rgba, with_alpha};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskGrouping {
    When,
    List,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskCarryPayload {
    pub task: TaskVmSnapshot,
    pub position: Point<Pixels>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskVmSnapshot {
    pub id: i64,
    pub calendar_id: i64,
    pub summary: String,
    pub notes: Option<String>,
    pub priority: i64,
    pub color: Option<String>,
    pub can_write: bool,
}

impl From<&TaskVm> for TaskVmSnapshot {
    fn from(t: &TaskVm) -> Self {
        Self {
            id: t.id,
            calendar_id: t.calendar_id,
            summary: t.summary.clone(),
            notes: t.notes.clone(),
            priority: t.priority,
            color: t.color.clone(),
            can_write: t.can_write,
        }
    }
}

fn clone_task_vm(t: &TaskVm) -> TaskVm {
    TaskVm {
        id: t.id,
        calendar_id: t.calendar_id,
        summary: t.summary.clone(),
        notes: t.notes.clone(),
        due_ms: t.due_ms,
        due_all_day: t.due_all_day,
        completed: t.completed,
        completed_ms: t.completed_ms,
        status: t.status.clone(),
        calendar: t.calendar.clone(),
        color: t.color.clone(),
        priority: t.priority,
        can_write: t.can_write,
        repeats: t.repeats,
    }
}

fn clone_task_list_vm(l: &TaskListVm) -> TaskListVm {
    TaskListVm {
        calendar_id: l.calendar_id,
        name: l.name.clone(),
        color: l.color.clone(),
        local: l.local,
    }
}

pub type CarryCallback = Rc<dyn Fn(TaskVmSnapshot, Point<Pixels>, &mut Window, &mut App)>;
pub type CloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

struct InlineEditorState {
    task_id: i64,
    orig_calendar_id: i64,
    orig_status: String,
    summary_input: Entity<TextInput>,
    list_select: Entity<Select<i64>>,
    date_field: Entity<DateField>,
    time_field: Entity<TimeField>,
    priority_select: Entity<Select<i64>>,
    status_select: Entity<Select<String>>,
    notes_area: Entity<TextArea>,
    saving: bool,
}

struct InlineNewLineState {
    list_id: i64,
    summary_input: Entity<TextInput>,
    date_field: Entity<DateField>,
    time_field: Entity<TimeField>,
    show_when: bool,
    busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListNamingTarget {
    New,
    Rename(i64),
}

struct ListNamingState {
    target: ListNamingTarget,
    input: Entity<TextInput>,
    busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmDelete {
    None,
    Task(i64),
    List(i64),
}

struct CarryPress {
    task: TaskVmSnapshot,
    origin: Point<Pixels>,
    started_carry: bool,
}

struct ResizeDrag {
    origin_x: f64,
    start_width: i64,
}

pub struct TasksSidebar {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    resize_focus: FocusHandle,
    scroll: ScrollHandle,

    grouping: TaskGrouping,
    filter_list_id: Option<i64>,
    new_title_input: Entity<TextInput>,
    add_list_select: Entity<Select<Option<i64>>>,
    last_list_sig: Vec<(i64, String)>,

    editor: Option<InlineEditorState>,
    new_line: Option<InlineNewLineState>,
    list_naming: Option<ListNamingState>,
    confirm_delete: ConfirmDelete,

    earlier_open: bool,
    earlier_input: Entity<TextInput>,
    earlier_query: String,
    earlier_rows: Option<Vec<TaskVm>>,
    earlier_more: bool,
    earlier_seq: u64,

    busy_ids: HashSet<i64>,
    pending_repeat_check: Option<(i64, Option<i64>, String)>,
    moved_note: Option<String>,
    local_note: Option<String>,
    flash_task_id: Option<i64>,

    resize_drag: Option<ResizeDrag>,
    carry_press: Option<CarryPress>,
    suppress_next_edit_id: Option<i64>,

    on_close: Option<CloseCallback>,
    on_carry_start: Option<CarryCallback>,
    _sub: Subscription,
}

impl TasksSidebar {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let t = store.read(cx).tokens.clone();
        let lists: Vec<TaskListVm> = store
            .read(cx)
            .task_lists
            .iter()
            .map(clone_task_list_vm)
            .collect();

        let new_title_input = cx.new(|cx| TextInput::new("", "Add a task…", &t, cx));
        let add_choices = Self::build_add_choices(&lists);
        let add_list_select = cx.new(|cx| Select::new(add_choices, None, &t, cx).min_width(96.0));
        let earlier_input = cx.new(|cx| TextInput::new("", "Search done tasks…", &t, cx));

        let mut me = Self {
            store: store.clone(),
            focus_handle: cx.focus_handle(),
            resize_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            grouping: TaskGrouping::When,
            filter_list_id: None,
            new_title_input,
            add_list_select,
            last_list_sig: lists
                .iter()
                .map(|l| (l.calendar_id, l.name.clone()))
                .collect(),
            editor: None,
            new_line: None,
            list_naming: None,
            confirm_delete: ConfirmDelete::None,
            earlier_open: false,
            earlier_input,
            earlier_query: String::new(),
            earlier_rows: None,
            earlier_more: false,
            earlier_seq: 0,
            busy_ids: HashSet::new(),
            pending_repeat_check: None,
            moved_note: None,
            local_note: None,
            flash_task_id: None,
            resize_drag: None,
            carry_press: None,
            suppress_next_edit_id: None,
            on_close: None,
            on_carry_start: None,
            _sub: cx.observe(&store, Self::on_store_changed),
        };
        me.rewire_top_inputs(cx);
        me
    }

    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }

    pub fn on_carry_start(
        mut self,
        f: impl Fn(TaskVmSnapshot, Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_carry_start = Some(Rc::new(f));
        self
    }

    fn build_add_choices(lists: &[TaskListVm]) -> Vec<SelectOption<Option<i64>>> {
        let mut out = vec![SelectOption {
            value: None,
            label: SharedString::from("All lists"),
        }];
        for l in lists {
            out.push(SelectOption {
                value: Some(l.calendar_id),
                label: SharedString::from(l.name.clone()),
            });
        }
        out
    }

    fn rewire_top_inputs(&mut self, cx: &mut Context<Self>) {
        let t = self.store.read(cx).tokens.clone();
        let weak_submit = cx.weak_entity();
        self.new_title_input = cx.new(|cx| {
            TextInput::new("", "Add a task…", &t, cx).on_submit(move |_window, cx| {
                let _ = weak_submit.update(cx, |this, cx| this.add_top_task(cx));
            })
        });

        let weak_pick = cx.weak_entity();
        let lists: Vec<TaskListVm> = self
            .store
            .read(cx)
            .task_lists
            .iter()
            .map(clone_task_list_vm)
            .collect();
        self.add_list_select = cx.new(|cx| {
            Select::new(Self::build_add_choices(&lists), self.filter_list_id, &t, cx)
                .min_width(92.0)
                .on_change(move |picked, _window, cx| {
                    let picked = *picked;
                    let _ = weak_pick.update(cx, |this, cx| {
                        this.filter_list_id = picked;
                        cx.notify();
                    });
                })
        });

        let weak_earlier = cx.weak_entity();
        self.earlier_input = cx.new(|cx| {
            TextInput::new("", "Search done tasks…", &t, cx).on_change(move |q, _window, cx| {
                let q = q.to_string();
                let _ = weak_earlier.update(cx, |this, cx| {
                    this.earlier_query = q;
                    this.load_earlier(30, 0, cx);
                });
            })
        });
    }

    fn on_store_changed(&mut self, store: Entity<CalendarStore>, cx: &mut Context<Self>) {
        let (tokens, lists, tasks, focus_id, now_ms, time_fmt, date_fmt, tz) = {
            let s = store.read(cx);
            (
                s.tokens.clone(),
                s.task_lists
                    .iter()
                    .map(clone_task_list_vm)
                    .collect::<Vec<_>>(),
                s.tasks.iter().map(clone_task_vm).collect::<Vec<_>>(),
                s.focus_task_id,
                crate::now_ms(),
                s.time_format,
                s.date_format,
                s.tz(),
            )
        };

        // Sync tokens onto persistent inputs
        self.new_title_input
            .update(cx, |inp, cx| inp.set_tokens(tokens.clone(), cx));
        self.add_list_select
            .update(cx, |sel, cx| sel.set_tokens(tokens.clone(), cx));
        self.earlier_input
            .update(cx, |inp, cx| inp.set_tokens(tokens.clone(), cx));

        let sig: Vec<(i64, String)> = lists
            .iter()
            .map(|l| (l.calendar_id, l.name.clone()))
            .collect();
        if sig != self.last_list_sig {
            self.last_list_sig = sig;
            let choices = Self::build_add_choices(&lists);
            self.add_list_select
                .update(cx, |sel, cx| sel.set_options(choices, cx));
            if let Some(fid) = self.filter_list_id {
                if !lists.iter().any(|l| l.calendar_id == fid) {
                    self.filter_list_id = None;
                    self.add_list_select
                        .update(cx, |sel, cx| sel.set_selected(None, cx));
                }
            }
        }

        // Check repeating task advance message
        if let Some((tid, prev_due, summary)) = self.pending_repeat_check.take() {
            if let Some(after) = tasks.iter().find(|t| t.id == tid) {
                if !after.completed && after.due_ms.is_some() && after.due_ms != prev_due {
                    let due = due_label_in(after, now_ms, time_fmt, date_fmt, &tz);
                    self.moved_note = Some(format!("“{summary}” is done. Next one: {due}."));
                }
            }
        }

        // Clear busy flags once tasks refresh
        self.busy_ids.clear();

        // Reload earlier done tasks if open
        if self.earlier_open && self.earlier_rows.is_none() {
            self.load_earlier(30, 0, cx);
        }

        // Handle search-result focus landing
        if let Some(fid) = focus_id {
            store.update(cx, |s, _| {
                s.focus_task_id = None;
            });
            self.flash_task_id = Some(fid);
            if let Some(idx) = tasks.iter().position(|t| t.id == fid) {
                self.scroll.scroll_to_item(idx);
            }
            let weak = cx.weak_entity();
            let bg = cx.background_executor().clone();
            cx.spawn(async move |_this, cx| {
                bg.timer(std::time::Duration::from_millis(1200)).await;
                let _ = weak.update(cx, |this, cx| {
                    if this.flash_task_id == Some(fid) {
                        this.flash_task_id = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }

        cx.notify();
    }

    fn target_list_id(&self, lists: &[TaskListVm]) -> Option<i64> {
        if let Some(fid) = self.filter_list_id {
            lists
                .iter()
                .find(|l| l.calendar_id == fid)
                .map(|l| l.calendar_id)
        } else {
            lists.first().map(|l| l.calendar_id)
        }
    }

    pub fn add_top_task(&mut self, cx: &mut Context<Self>) {
        let title = self.new_title_input.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        let lists: Vec<TaskListVm> = self
            .store
            .read(cx)
            .task_lists
            .iter()
            .map(clone_task_list_vm)
            .collect();
        let Some(cal_id) = self.target_list_id(&lists) else {
            return;
        };
        self.local_note = None;
        self.new_title_input
            .update(cx, |inp, cx| inp.set_value("", cx));
        self.store.update(cx, |s, cx| {
            s.create_task(cal_id, title, None, None, None, cx);
        });
        cx.notify();
    }

    fn start_new_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.grouping = TaskGrouping::List;
        self.confirm_delete = ConfirmDelete::None;
        let t = self.store.read(cx).tokens.clone();
        let weak_save = cx.weak_entity();
        let weak_esc = cx.weak_entity();
        let input = cx.new(|cx| {
            TextInput::new("", "List name", &t, cx)
                .on_submit(move |_, cx| {
                    let _ = weak_save.update(cx, |this, cx| this.save_list_name(cx));
                })
                .on_escape(move |_, cx| {
                    let _ = weak_esc.update(cx, |this, cx| {
                        this.list_naming = None;
                        cx.notify();
                    });
                })
        });
        input.update(cx, |inp, cx| inp.focus(window, cx));
        self.list_naming = Some(ListNamingState {
            target: ListNamingTarget::New,
            input,
            busy: false,
        });
        cx.notify();
    }

    fn start_rename_list(
        &mut self,
        id: i64,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_delete = ConfirmDelete::None;
        let t = self.store.read(cx).tokens.clone();
        let weak_save = cx.weak_entity();
        let weak_esc = cx.weak_entity();
        let input = cx.new(|cx| {
            TextInput::new(name.to_string(), "List name", &t, cx)
                .on_submit(move |_, cx| {
                    let _ = weak_save.update(cx, |this, cx| this.save_list_name(cx));
                })
                .on_escape(move |_, cx| {
                    let _ = weak_esc.update(cx, |this, cx| {
                        this.list_naming = None;
                        cx.notify();
                    });
                })
        });
        input.update(cx, |inp, cx| {
            inp.select_all(cx);
            inp.focus(window, cx);
        });
        self.list_naming = Some(ListNamingState {
            target: ListNamingTarget::Rename(id),
            input,
            busy: false,
        });
        cx.notify();
    }

    fn save_list_name(&mut self, cx: &mut Context<Self>) {
        let Some(ref mut naming) = self.list_naming else {
            return;
        };
        if naming.busy {
            return;
        }
        let wanted = naming.input.read(cx).value().trim().to_string();
        if wanted.is_empty() {
            return;
        }
        naming.busy = true;
        let target = naming.target;
        self.list_naming = None;
        self.store.update(cx, |s, cx| match target {
            ListNamingTarget::New => s.create_task_list(wanted, cx),
            ListNamingTarget::Rename(id) => s.rename_task_list(id, wanted, cx),
        });
        cx.notify();
    }

    fn toggle_task(&mut self, task: &TaskVm, cx: &mut Context<Self>) {
        if !task.can_write || self.busy_ids.contains(&task.id) {
            return;
        }
        self.local_note = None;
        self.moved_note = None;
        self.busy_ids.insert(task.id);
        if task.repeats && !task.completed {
            self.pending_repeat_check = Some((task.id, task.due_ms, task.summary.clone()));
        }
        let id = task.id;
        let next = !task.completed;
        self.store.update(cx, |s, cx| {
            s.set_task_completed(id, next, cx);
        });
        if self.earlier_open {
            self.load_earlier(30, 0, cx);
        }
        cx.notify();
    }

    fn open_editor(&mut self, task: &TaskVm, window: &mut Window, cx: &mut Context<Self>) {
        if !task.can_write {
            return;
        }
        let (t, lists, week_start, time_fmt, tz) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.task_lists
                    .iter()
                    .map(clone_task_list_vm)
                    .collect::<Vec<_>>(),
                s.week_start,
                s.time_format,
                s.tz(),
            )
        };

        let date_str = task
            .due_ms
            .map(|ms| date_input_value_in(ms, &tz))
            .unwrap_or_default();
        let time_str = time_input_value_in(task, &tz);

        let summary_input = cx.new(|cx| TextInput::new(task.summary.clone(), "Task title", &t, cx));
        summary_input.update(cx, |inp, cx| inp.focus(window, cx));

        let mut list_opts: Vec<SelectOption<i64>> = lists
            .iter()
            .map(|l| SelectOption {
                value: l.calendar_id,
                label: SharedString::from(l.name.clone()),
            })
            .collect();
        if !list_opts.iter().any(|o| o.value == task.calendar_id) {
            list_opts.insert(
                0,
                SelectOption {
                    value: task.calendar_id,
                    label: SharedString::from(task.calendar.clone()),
                },
            );
        }
        let list_select =
            cx.new(|cx| Select::new(list_opts, task.calendar_id, &t, cx).min_width(140.0));

        let date_field =
            cx.new(|cx| DateField::new(date_str.clone(), week_start, tz.clone(), &t, cx));
        let is_today = date_str.is_empty() || date_str == date_input_value_in(crate::now_ms(), &tz);
        let weak_date = date_field.downgrade();
        let tz_for_time = tz.clone();
        let time_field = cx.new(|cx| {
            let mut tf = TimeField::new(time_str, "hh:mm", time_fmt, tz.clone(), &t, cx).on_change(
                move |v, _w, cx| {
                    if !v.is_empty() {
                        let _ = weak_date.update(cx, |df, cx| {
                            if df.value().trim().is_empty() {
                                df.set_value(
                                    date_input_value_in(crate::now_ms(), &tz_for_time),
                                    cx,
                                );
                            }
                        });
                    }
                },
            );
            tf.set_date_context((!date_str.is_empty()).then_some(date_str), is_today, cx);
            tf
        });

        let prio_opts: Vec<SelectOption<i64>> = PRIORITY_CHOICES
            .iter()
            .map(|&(val, lbl)| SelectOption {
                value: val,
                label: SharedString::from(lbl),
            })
            .collect();
        let prio_val = priority_option(task.priority);
        let priority_select =
            cx.new(|cx| Select::new(prio_opts, prio_val, &t, cx).min_width(120.0));

        let status_opts: Vec<SelectOption<String>> = STATUS_CHOICES
            .iter()
            .map(|&(id, name)| SelectOption {
                value: id.to_string(),
                label: SharedString::from(name),
            })
            .collect();
        let status_select =
            cx.new(|cx| Select::new(status_opts, task.status.clone(), &t, cx).min_width(120.0));

        let notes_area = cx.new(|cx| {
            TextArea::new(task.notes.clone().unwrap_or_default(), "Notes", &t, cx)
                .min_height_px(52.0)
                .max_height_px(120.0)
        });

        self.editor = Some(InlineEditorState {
            task_id: task.id,
            orig_calendar_id: task.calendar_id,
            orig_status: task.status.clone(),
            summary_input,
            list_select,
            date_field,
            time_field,
            priority_select,
            status_select,
            notes_area,
            saving: false,
        });
        cx.notify();
    }

    fn save_editor(&mut self, cx: &mut Context<Self>) {
        let Some(ref mut ed) = self.editor else {
            return;
        };
        if ed.saving {
            return;
        }
        let summary = ed.summary_input.read(cx).value().trim().to_string();
        if summary.is_empty() || ed.time_field.read(cx).is_invalid() {
            return;
        }
        let date_str = ed.date_field.read(cx).value().to_string();
        let time_str = ed.time_field.read(cx).value().to_string();
        let tz = self.store.read(cx).tz();
        let (due_ms, due_all_day) = due_from_inputs_in(&date_str, &time_str, &tz);
        let notes_raw = ed.notes_area.read(cx).value().trim().to_string();
        let notes = (!notes_raw.is_empty()).then_some(notes_raw);
        let list_id = *ed.list_select.read(cx).selected();
        let cal_move = (list_id != ed.orig_calendar_id).then_some(list_id);
        let new_prio = *ed.priority_select.read(cx).selected();
        let raw_task_prio = self
            .store
            .read(cx)
            .tasks
            .iter()
            .find(|t| t.id == ed.task_id)
            .map(|t| t.priority)
            .unwrap_or(0);
        let final_prio = if priority_option(raw_task_prio) == new_prio {
            raw_task_prio
        } else {
            new_prio
        };
        let new_status = ed.status_select.read(cx).selected().clone();
        let orig_status = ed.orig_status.clone();
        let task_id = ed.task_id;
        ed.saving = true;
        self.editor = None;

        self.store.update(cx, |s, cx| {
            if new_status != orig_status {
                s.set_task_status(task_id, new_status, cx);
            }
            s.update_task(
                task_id,
                summary,
                due_ms,
                due_all_day,
                notes,
                cal_move,
                final_prio,
                cx,
            );
        });
        cx.notify();
    }

    fn open_new_line(&mut self, list_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let (t, week_start, time_fmt, tz) = {
            let s = self.store.read(cx);
            (s.tokens.clone(), s.week_start, s.time_format, s.tz())
        };
        let weak_enter = cx.weak_entity();
        let weak_esc = cx.weak_entity();
        let summary_input = cx.new(|cx| {
            TextInput::new("", "New task", &t, cx)
                .on_submit(move |w, cx| {
                    let _ = weak_enter.update(cx, |this, cx| this.submit_new_line(w, cx));
                })
                .on_escape(move |_, cx| {
                    let _ = weak_esc.update(cx, |this, cx| {
                        this.new_line = None;
                        cx.notify();
                    });
                })
        });
        summary_input.update(cx, |inp, cx| inp.focus(window, cx));
        let date_field = cx.new(|cx| DateField::new("", week_start, tz.clone(), &t, cx));
        let weak_df = date_field.downgrade();
        let tz_for_t = tz.clone();
        let time_field = cx.new(|cx| {
            TimeField::new("", "hh:mm", time_fmt, tz, &t, cx).on_change(move |v, _, cx| {
                if !v.is_empty() {
                    let _ = weak_df.update(cx, |df, cx| {
                        if df.value().trim().is_empty() {
                            df.set_value(date_input_value_in(crate::now_ms(), &tz_for_t), cx);
                        }
                    });
                }
            })
        });

        self.new_line = Some(InlineNewLineState {
            list_id,
            summary_input,
            date_field,
            time_field,
            show_when: false,
            busy: false,
        });
        cx.notify();
    }

    fn submit_new_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ref mut nl) = self.new_line else {
            return;
        };
        if nl.busy || nl.time_field.read(cx).is_invalid() {
            return;
        }
        let summary = nl.summary_input.read(cx).value().trim().to_string();
        if summary.is_empty() {
            return;
        }
        let list_id = nl.list_id;
        let d_str = nl.date_field.read(cx).value().to_string();
        let t_str = nl.time_field.read(cx).value().to_string();
        let tz = self.store.read(cx).tz();
        let (due_ms, due_all_day) = due_from_inputs_in(&d_str, &t_str, &tz);

        nl.summary_input.update(cx, |inp, cx| {
            inp.set_value("", cx);
            inp.focus(window, cx);
        });
        nl.date_field.update(cx, |df, cx| df.set_value("", cx));
        nl.time_field.update(cx, |tf, cx| tf.set_value("", cx));
        nl.show_when = false;

        self.store.update(cx, |s, cx| {
            s.create_task(list_id, summary, due_ms, Some(due_all_day), None, cx);
        });
        cx.notify();
    }

    fn load_earlier(&mut self, count: usize, offset: usize, cx: &mut Context<Self>) {
        self.earlier_seq += 1;
        let seq = self.earlier_seq;
        let query = self.earlier_query.trim().to_string();
        let tz = self.store.read(cx).tz();
        let before_ms = today_start_ms_in(crate::now_ms(), &tz);
        let weak = cx.weak_entity();
        self.store.update(cx, |s, cx| {
            s.fetch_done_tasks(
                query,
                Some(before_ms),
                offset,
                count,
                move |_store, res, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if this.earlier_seq != seq {
                            return;
                        }
                        match res {
                            Ok(page) => {
                                if offset == 0 {
                                    this.earlier_rows = Some(page.tasks);
                                } else {
                                    let mut prev = this.earlier_rows.take().unwrap_or_default();
                                    prev.extend(page.tasks);
                                    this.earlier_rows = Some(prev);
                                }
                                this.earlier_more = page.more;
                            }
                            Err(e) => {
                                this.local_note = Some(e);
                            }
                        }
                        cx.notify();
                    });
                },
                cx,
            );
        });
    }

    fn set_width(&mut self, width: i64, persist: bool, cx: &mut Context<Self>) {
        let clamped = clamp_tasks_width(width as f64);
        self.store.update(cx, |s, cx| {
            s.tasks_width = clamped;
            if persist {
                s.set_setting(Setting::TasksWidth(clamped), cx);
            }
            cx.notify();
        });
    }

    fn render_done_row(
        &self,
        task: &TaskVm,
        dated: bool,
        now_ms: i64,
        date_fmt: crate::backend::settings::DateFormat,
        tz: &jiff::tz::TimeZone,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = &self.store.read(cx).tokens;
        let cal_col = parse_hex_rgba(task.color.as_deref().unwrap_or(""), t.accent);
        let disabled = !task.can_write || self.busy_ids.contains(&task.id);
        let task_clone = clone_task_vm(task);
        let entity = cx.entity();

        div()
            .id(("task-done-row", task.id as u64))
            .w_full()
            .px(px(6.0))
            .py(px(5.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.035))))
            .child(
                Checkbox::new(("task-done-chk", task.id as u64), true, t)
                    .disabled(disabled)
                    .on_toggle(move |_, _, cx| {
                        entity.update(cx, |this, cx| this.toggle_task(&task_clone, cx));
                    }),
            )
            .child(
                div()
                    .w(px(2.0))
                    .h(px(13.0))
                    .flex_none()
                    .rounded(px(1.0))
                    .bg(Hsla::from(cal_col)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(t.scale.px(12.0))
                    .text_color(Hsla::from(t.muted))
                    .line_through()
                    .truncate()
                    .child(SharedString::from(task.summary.clone())),
            )
            .when(dated, |el| {
                el.child(
                    div()
                        .flex_none()
                        .text_size(px(11.0))
                        .text_color(Hsla::from(t.muted))
                        .child(SharedString::from(done_label_in(
                            task, now_ms, date_fmt, tz,
                        ))),
                )
            })
    }
}

impl Focusable for TasksSidebar {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TasksSidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now_ms = crate::now_ms();
        let (t, tasks, lists, task_sort, week_start, time_fmt, date_fmt, tz, width) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.tasks.iter().map(clone_task_vm).collect::<Vec<_>>(),
                s.task_lists
                    .iter()
                    .map(clone_task_list_vm)
                    .collect::<Vec<_>>(),
                s.task_sort,
                s.week_start,
                s.time_format,
                s.date_format,
                s.tz(),
                s.tasks_width,
            )
        };

        let open_tasks: Vec<TaskVm> = tasks
            .iter()
            .filter(|t| !t.completed)
            .map(clone_task_vm)
            .collect();
        let done_today: Vec<TaskVm> = tasks
            .iter()
            .filter(|t| done_today_in(t, now_ms, &tz))
            .map(clone_task_vm)
            .collect();
        let target_list_name = self
            .target_list_id(&lists)
            .and_then(|id| lists.iter().find(|l| l.calendar_id == id))
            .map(|l| l.name.clone());

        struct GroupBlock<'a> {
            key: String,
            label: String,
            warn: bool,
            list: Option<&'a TaskListVm>,
            rows: Vec<&'a TaskVm>,
        }

        let groups: Vec<GroupBlock<'_>> = match self.grouping {
            TaskGrouping::When => WHEN_ORDER
                .iter()
                .filter_map(|&w| {
                    let matching: Vec<TaskVm> = open_tasks
                        .iter()
                        .filter(|t| when_of_in(t, now_ms, week_start, &tz) == w)
                        .map(clone_task_vm)
                        .collect();
                    if matching.is_empty() {
                        return None;
                    }
                    let warn = w == crate::ui::logic::taskdates::When::Overdue
                        && matching.iter().any(|t| t.status != "cancelled");
                    // Map back to references in `open_tasks` sorted cleanly
                    let mut refs: Vec<&TaskVm> = open_tasks
                        .iter()
                        .filter(|t| when_of_in(t, now_ms, week_start, &tz) == w)
                        .collect();
                    let sorted_owned = sorted_task_refs(&matching, task_sort);
                    refs.sort_by_key(|r| {
                        sorted_owned
                            .iter()
                            .position(|s| s.id == r.id)
                            .unwrap_or(usize::MAX)
                    });
                    Some(GroupBlock {
                        key: format!("w-{w:?}"),
                        label: w.label().to_string(),
                        warn,
                        list: None,
                        rows: refs,
                    })
                })
                .collect(),
            TaskGrouping::List => lists
                .iter()
                .map(|l| {
                    let matching: Vec<TaskVm> = open_tasks
                        .iter()
                        .filter(|t| t.calendar_id == l.calendar_id)
                        .map(clone_task_vm)
                        .collect();
                    let sorted_owned = sorted_task_refs(&matching, task_sort);
                    let mut refs: Vec<&TaskVm> = open_tasks
                        .iter()
                        .filter(|t| t.calendar_id == l.calendar_id)
                        .collect();
                    refs.sort_by_key(|r| {
                        sorted_owned
                            .iter()
                            .position(|s| s.id == r.id)
                            .unwrap_or(usize::MAX)
                    });
                    GroupBlock {
                        key: format!("l-{}", l.calendar_id),
                        label: l.name.clone(),
                        warn: false,
                        list: Some(l),
                        rows: refs,
                    }
                })
                .collect(),
        };

        let on_close = self.on_close.clone();
        let store_sort_d = self.store.clone();
        let store_sort_p = self.store.clone();
        let store_local_list = self.store.clone();

        div()
            .id("tasks-sidebar-root")
            .debug_selector(|| "tasks-sidebar-root".into())
            .track_focus(&self.focus_handle)
            .relative()
            .flex_none()
            .w(t.scale.px(width as f32))
            .h_full()
            .border_r_1()
            .border_color(Hsla::from(t.hairline))
            .flex()
            .flex_col()
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if let Some(ref rd) = this.resize_drag {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        let dx = f32::from(ev.position.x) as f64 - rd.origin_x;
                        let factor = f64::from(this.store.read(cx).tokens.scale.factor().max(0.5));
                        let next = (rd.start_width as f64 + dx / factor).round() as i64;
                        this.set_width(next, false, cx);
                        cx.stop_propagation();
                        return;
                    } else {
                        let w = this.store.read(cx).tasks_width;
                        this.resize_drag = None;
                        this.set_width(w, true, cx);
                    }
                }
                if let Some(ref mut cp) = this.carry_press {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        let dx = f32::from(ev.position.x - cp.origin.x) as f64;
                        let dy = f32::from(ev.position.y - cp.origin.y) as f64;
                        if !cp.started_carry && began_drag(dx, dy, 6.0) {
                            cp.started_carry = true;
                            this.suppress_next_edit_id = Some(cp.task.id);
                            if let Some(ref cb) = this.on_carry_start {
                                let cb = cb.clone();
                                cb(cp.task.clone(), ev.position, window, cx);
                            }
                        }
                    } else {
                        this.carry_press = None;
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    if let Some(rd) = this.resize_drag.take() {
                        let w = this.store.read(cx).tasks_width;
                        if w != rd.start_width {
                            this.set_width(w, true, cx);
                        }
                        cx.stop_propagation();
                    }
                    if this.carry_press.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            // Top bar
            .child(
                div()
                    .w_full()
                    .px(px(12.0))
                    .pt(px(12.0))
                    .pb(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.scale.px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Hsla::from(t.text))
                                    .child("Tasks"),
                            )
                            .child(
                                Button::new("tasks-close-btn", &t)
                                    .label("×")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Xs)
                                    .on_click(move |_, window, cx| {
                                        if let Some(ref cb) = on_close {
                                            cb(window, cx);
                                        }
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            // Grouping segmented control
                            .child(
                                div()
                                    .flex()
                                    .gap(px(2.0))
                                    .p(px(2.0))
                                    .rounded(px(7.0))
                                    .bg(Hsla::from(with_alpha(t.text, 0.04)))
                                    .child(
                                        Button::new("tasks-group-when", &t)
                                            .label("By when")
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .active(self.grouping == TaskGrouping::When)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.grouping = TaskGrouping::When;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("tasks-group-list", &t)
                                            .label("By list")
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .active(self.grouping == TaskGrouping::List)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.grouping = TaskGrouping::List;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            // Sort segmented control
                            .child(
                                div()
                                    .flex()
                                    .gap(px(2.0))
                                    .p(px(2.0))
                                    .rounded(px(7.0))
                                    .bg(Hsla::from(with_alpha(t.text, 0.04)))
                                    .child(
                                        Button::new("tasks-sort-date", &t)
                                            .label("Date")
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .active(task_sort == TaskSort::Date)
                                            .on_click(move |_, _, cx| {
                                                store_sort_d.update(cx, |s, cx| {
                                                    s.task_sort = TaskSort::Date;
                                                    s.set_setting(
                                                        Setting::TaskSort(TaskSort::Date),
                                                        cx,
                                                    );
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("tasks-sort-priority", &t)
                                            .label("Priority")
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .active(task_sort == TaskSort::Priority)
                                            .on_click(move |_, _, cx| {
                                                store_sort_p.update(cx, |s, cx| {
                                                    s.task_sort = TaskSort::Priority;
                                                    s.set_setting(
                                                        Setting::TaskSort(TaskSort::Priority),
                                                        cx,
                                                    );
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            // Status / error banners
            .when_some(self.local_note.clone(), |el, msg| {
                el.child(
                    div()
                        .mx(px(12.0))
                        .mb(px(8.0))
                        .text_size(px(11.5))
                        .text_color(Hsla::from(t.error))
                        .child(SharedString::from(msg)),
                )
            })
            .when_some(self.moved_note.clone(), |el, msg| {
                el.child(
                    div()
                        .mx(px(12.0))
                        .mb(px(8.0))
                        .text_size(px(11.5))
                        .text_color(Hsla::from(t.muted))
                        .child(SharedString::from(msg)),
                )
            })
            // Quick-add input row
            .when(!lists.is_empty(), |el| {
                let placeholder_msg = if lists.len() > 1 {
                    if let Some(ref name) = target_list_name {
                        format!("Add to {name}…")
                    } else {
                        "Add a task…".into()
                    }
                } else {
                    "Add a task…".into()
                };
                let _ = placeholder_msg;
                el.child(
                    div()
                        .mx(px(12.0))
                        .mb(px(10.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("tasks-new-input")
                                .debug_selector(|| "tasks-new-input".into())
                                .flex_1()
                                .min_w_0()
                                .child(self.new_title_input.clone()),
                        )
                        .when(lists.len() > 1, |el| {
                            el.child(self.add_list_select.clone())
                        })
                        .child(
                            Button::new("tasks-new-list-icon", &t)
                                .label("+≡")
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_new_list(window, cx);
                                })),
                        ),
                )
            })
            // Scrollable body
            .child(
                div()
                    .id("tasks-scroll-rows")
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .pb(px(12.0))
                    .flex()
                    .flex_col()
                    .when(
                        tasks.is_empty() && (lists.is_empty() || self.grouping == TaskGrouping::When),
                        |el| {
                            el.when(!lists.is_empty(), |el| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(10.0))
                                        .text_size(t.scale.px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child("No tasks yet."),
                                )
                            })
                            .when(lists.is_empty(), |el| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(10.0))
                                        .text_size(t.scale.px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child("No task lists yet. Keep them on this machine, or connect an iCloud or CalDAV account (Settings → Accounts) to keep them on a server."),
                                )
                                .child(
                                    div().px(px(6.0)).child(
                                        Button::new("tasks-make-local-list", &t)
                                            .label("Create a list on this device")
                                            .variant(ButtonVariant::Secondary)
                                            .on_click(move |_, _, cx| {
                                                store_local_list.update(cx, |s, cx| {
                                                    s.create_local_task_list(cx);
                                                });
                                            }),
                                    ),
                                )
                            })
                        },
                    )
                    .when(
                        !(tasks.is_empty()
                            && (lists.is_empty() || self.grouping == TaskGrouping::When)),
                        |el| {
                            el.children(groups.into_iter().map(|g| {
                                let count = g
                                    .rows
                                    .iter()
                                    .filter(|r| r.status != "cancelled")
                                    .count();
                                let list_info = g.list.map(clone_task_list_vm);
                                let list_id_opt = list_info.as_ref().map(|l| l.calendar_id);
                                let is_naming_this = list_id_opt.is_some()
                                    && matches!(
                                        self.list_naming.as_ref().map(|n| n.target),
                                        Some(ListNamingTarget::Rename(rid)) if Some(rid) == list_id_opt
                                    );
                                let is_confirm_del_list = list_id_opt.is_some()
                                    && self.confirm_delete == ConfirmDelete::List(list_id_opt.unwrap());

                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        // Group Header
                                        div()
                                            .id(("task-group-head", g.key.len()))
                                            .px(px(6.0))
                                            .pt(px(10.0))
                                            .pb(px(5.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(7.0))
                                            .when_some(list_info.as_ref(), |el, l| {
                                                let col = parse_hex_rgba(
                                                    l.color.as_deref().unwrap_or(""),
                                                    t.accent,
                                                );
                                                el.child(
                                                    div()
                                                        .w(px(2.0))
                                                        .h(px(13.0))
                                                        .flex_none()
                                                        .rounded(px(1.0))
                                                        .bg(Hsla::from(col)),
                                                )
                                            })
                                            .when(is_naming_this, |el| {
                                                let inp = self
                                                    .list_naming
                                                    .as_ref()
                                                    .unwrap()
                                                    .input
                                                    .clone();
                                                el.child(div().flex_1().min_w_0().child(inp))
                                                    .child(
                                                        Button::new("list-rename-save", &t)
                                                            .label("Save")
                                                            .size(ButtonSize::Xs)
                                                            .variant(ButtonVariant::Ghost)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.save_list_name(cx);
                                                            })),
                                                    )
                                                    .child(
                                                        Button::new("list-rename-cancel", &t)
                                                            .label("Cancel")
                                                            .size(ButtonSize::Xs)
                                                            .variant(ButtonVariant::Ghost)
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.list_naming = None;
                                                                cx.notify();
                                                            })),
                                                    )
                                            })
                                            .when(!is_naming_this, |el| {
                                                el.child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(Hsla::from(if g.warn {
                                                            t.error
                                                        } else {
                                                            t.text
                                                        }))
                                                        .truncate()
                                                        .child(SharedString::from(
                                                            g.label.to_uppercase(),
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .text_color(Hsla::from(t.muted))
                                                        .child(SharedString::from(format!(
                                                            "{count}"
                                                        ))),
                                                )
                                                .when_some(
                                                    list_info.as_ref().filter(|l| l.local),
                                                    |el, l| {
                                                        let lid = l.calendar_id;
                                                        let lname = l.name.clone();
                                                        el.child(
                                                            div()
                                                                .ml_auto()
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(2.0))
                                                                .child(
                                                                    Button::new(
                                                                        ("list-ren", lid as u64),
                                                                        &t,
                                                                    )
                                                                    .label("Rename")
                                                                    .size(ButtonSize::Xs)
                                                                    .variant(ButtonVariant::Ghost)
                                                                    .on_click(cx.listener(
                                                                        move |this, _, w, cx| {
                                                                            this.start_rename_list(
                                                                                lid, &lname, w, cx,
                                                                            );
                                                                        },
                                                                    )),
                                                                )
                                                                .child(
                                                                    Button::new(
                                                                        ("list-del", lid as u64),
                                                                        &t,
                                                                    )
                                                                    .label("Delete")
                                                                    .size(ButtonSize::Xs)
                                                                    .variant(ButtonVariant::Ghost)
                                                                    .on_click(cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            this.list_naming = None;
                                                                            this.confirm_delete =
                                                                                ConfirmDelete::List(
                                                                                    lid,
                                                                                );
                                                                            cx.notify();
                                                                        },
                                                                    )),
                                                                ),
                                                        )
                                                    },
                                                )
                                            }),
                                    )
                                    .when(is_confirm_del_list, |el| {
                                        let lid = list_id_opt.unwrap();
                                        let llabel = g.label.clone();
                                        el.child(
                                            div()
                                                .mx(px(6.0))
                                                .mb(px(6.0))
                                                .p(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(Hsla::from(with_alpha(t.error, 0.1)))
                                                .flex()
                                                .flex_col()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(Hsla::from(t.text))
                                                        .child(SharedString::from(format!(
                                                            "Delete “{llabel}” and all its tasks, done ones too?"
                                                        ))),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .gap(px(6.0))
                                                        .child(
                                                            Button::new(
                                                                ("list-del-yes", lid as u64),
                                                                &t,
                                                            )
                                                            .label("Delete list")
                                                            .size(ButtonSize::Xs)
                                                            .variant(ButtonVariant::Danger)
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.confirm_delete =
                                                                        ConfirmDelete::None;
                                                                    this.store.update(cx, |s, cx| {
                                                                        s.delete_task_list(lid, cx);
                                                                    });
                                                                    cx.notify();
                                                                },
                                                            )),
                                                        )
                                                        .child(
                                                            Button::new(
                                                                ("list-del-keep", lid as u64),
                                                                &t,
                                                            )
                                                            .label("Keep")
                                                            .size(ButtonSize::Xs)
                                                            .variant(ButtonVariant::Ghost)
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.confirm_delete =
                                                                        ConfirmDelete::None;
                                                                    cx.notify();
                                                                },
                                                            )),
                                                        ),
                                                ),
                                        )
                                    })
                                    .when(list_info.is_some() && g.rows.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(4.0))
                                                .text_size(px(11.5))
                                                .text_color(Hsla::from(t.muted))
                                                .child("Nothing on this list."),
                                        )
                                    })
                                    // Task rows
                                    .children(g.rows.into_iter().map(|task| {
                                        let is_editing = self
                                            .editor
                                            .as_ref()
                                            .is_some_and(|e| e.task_id == task.id);
                                        if is_editing {
                                            let ed = self.editor.as_ref().unwrap();
                                            let df_weak = ed.date_field.downgrade();
                                            let tf_weak = ed.time_field.downgrade();
                                            let df_weak2 = ed.date_field.downgrade();
                                            let tf_weak2 = ed.time_field.downgrade();
                                            let df_weak3 = ed.date_field.downgrade();
                                            let tf_weak3 = ed.time_field.downgrade();
                                            let df_weak4 = ed.date_field.downgrade();
                                            let tf_weak4 = ed.time_field.downgrade();
                                            let tz_q = tz.clone();
                                            let tz_q2 = tz.clone();
                                            let tz_q3 = tz.clone();

                                            return div()
                                                .id(("task-editor", task.id as u64))
                                                .my(px(2.0))
                                                .p(px(9.0))
                                                .rounded(px(8.0))
                                                .bg(Hsla::from(t.surface))
                                                .border_1()
                                                .border_color(Hsla::from(with_alpha(t.accent, 0.4)))
                                                .flex()
                                                .flex_col()
                                                .gap(px(8.0))
                                                .child(ed.summary_input.clone())
                                                .when(lists.len() > 1, |el| {
                                                    el.child(ed.list_select.clone())
                                                })
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_wrap()
                                                        .gap(px(4.0))
                                                        .child(
                                                            Button::new("ed-q-today", &t)
                                                                .label("Today")
                                                                .size(ButtonSize::Xs)
                                                                .on_click(move |_, _, cx| {
                                                                    let d = date_input_value_in(
                                                                        quick_due_in(
                                                                            QuickDueKind::Today,
                                                                            crate::now_ms(),
                                                                            &tz_q,
                                                                        ),
                                                                        &tz_q,
                                                                    );
                                                                    let _ = df_weak.update(cx, |df, cx| {
                                                                        df.set_value(d, cx);
                                                                    });
                                                                    let _ = tf_weak.update(cx, |tf, cx| {
                                                                        tf.set_value("", cx);
                                                                    });
                                                                }),
                                                        )
                                                        .child(
                                                            Button::new("ed-q-tmr", &t)
                                                                .label("Tomorrow")
                                                                .size(ButtonSize::Xs)
                                                                .on_click(move |_, _, cx| {
                                                                    let d = date_input_value_in(
                                                                        quick_due_in(
                                                                            QuickDueKind::Tomorrow,
                                                                            crate::now_ms(),
                                                                            &tz_q2,
                                                                        ),
                                                                        &tz_q2,
                                                                    );
                                                                    let _ = df_weak2.update(cx, |df, cx| {
                                                                        df.set_value(d, cx);
                                                                    });
                                                                    let _ = tf_weak2.update(cx, |tf, cx| {
                                                                        tf.set_value("", cx);
                                                                    });
                                                                }),
                                                        )
                                                        .child(
                                                            Button::new("ed-q-nextw", &t)
                                                                .label("Next week")
                                                                .size(ButtonSize::Xs)
                                                                .on_click(move |_, _, cx| {
                                                                    let d = date_input_value_in(
                                                                        quick_due_in(
                                                                            QuickDueKind::NextWeek,
                                                                            crate::now_ms(),
                                                                            &tz_q3,
                                                                        ),
                                                                        &tz_q3,
                                                                    );
                                                                    let _ = df_weak3.update(cx, |df, cx| {
                                                                        df.set_value(d, cx);
                                                                    });
                                                                    let _ = tf_weak3.update(cx, |tf, cx| {
                                                                        tf.set_value("", cx);
                                                                    });
                                                                }),
                                                        )
                                                        .child(
                                                            Button::new("ed-q-clr", &t)
                                                                .label("Clear")
                                                                .size(ButtonSize::Xs)
                                                                .variant(ButtonVariant::Ghost)
                                                                .on_click(move |_, _, cx| {
                                                                    let _ = df_weak4.update(cx, |df, cx| {
                                                                        df.set_value("", cx);
                                                                    });
                                                                    let _ = tf_weak4.update(cx, |tf, cx| {
                                                                        tf.set_value("", cx);
                                                                    });
                                                                }),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_wrap()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(ed.date_field.clone())
                                                        .child(ed.time_field.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .flex()
                                                                .flex_col()
                                                                .gap(px(2.0))
                                                                .child(
                                                                    div()
                                                                        .text_size(px(9.5))
                                                                        .text_color(Hsla::from(t.muted))
                                                                        .child("Priority"),
                                                                )
                                                                .child(ed.priority_select.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .flex()
                                                                .flex_col()
                                                                .gap(px(2.0))
                                                                .child(
                                                                    div()
                                                                        .text_size(px(9.5))
                                                                        .text_color(Hsla::from(t.muted))
                                                                        .child("Status"),
                                                                )
                                                                .child(ed.status_select.clone()),
                                                        ),
                                                )
                                                .child(ed.notes_area.clone())
                                                .child(
                                                    div()
                                                        .flex()
                                                        .justify_end()
                                                        .gap(px(6.0))
                                                        .child(
                                                            Button::new("ed-cancel", &t)
                                                                .label("Cancel")
                                                                .size(ButtonSize::Xs)
                                                                .variant(ButtonVariant::Outline)
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.editor = None;
                                                                    cx.notify();
                                                                })),
                                                        )
                                                        .child(
                                                            Button::new("ed-save", &t)
                                                                .label("Save")
                                                                .size(ButtonSize::Xs)
                                                                .variant(ButtonVariant::Primary)
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.save_editor(cx);
                                                                })),
                                                        ),
                                                )
                                                .into_any_element();
                                        }

                                        let tid = task.id;
                                        let cal_col = parse_hex_rgba(
                                            task.color.as_deref().unwrap_or(""),
                                            t.accent,
                                        );
                                        let disabled_chk =
                                            !task.can_write || self.busy_ids.contains(&tid);
                                        let is_flashed = self.flash_task_id == Some(tid);
                                        let is_cancelled = task.status == "cancelled";
                                        let is_in_prog = task.status == "in-process";
                                        let overdue = is_overdue_in(task, now_ms, &tz);
                                        let asking_del =
                                            self.confirm_delete == ConfirmDelete::Task(tid);

                                        let task_toggle = clone_task_vm(task);
                                        let task_edit = clone_task_vm(task);
                                        let task_snap = TaskVmSnapshot::from(&task_edit);
                                        let prio_lbl = priority_label(task.priority);
                                        let due_txt = due_label_in(
                                            task, now_ms, time_fmt, date_fmt, &tz,
                                        );

                                        div()
                                            .id(("tasks-row", tid as u64))
                                            .debug_selector(move || format!("tasks-row-{tid}"))
                                            .w_full()
                                            .px(px(6.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .when(is_flashed, |el| {
                                                el.bg(Hsla::from(with_alpha(t.accent, 0.28)))
                                            })
                                            .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.035))))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child({
                                                let weak_t = cx.weak_entity();
                                                div()
                                                    .id(("tasks-check", tid as u64))
                                                    .debug_selector(move || format!("tasks-check-{tid}"))
                                                    .child(
                                                        Checkbox::new(
                                                            ("t-chk", tid as u64),
                                                            false,
                                                            &t,
                                                        )
                                                        .disabled(disabled_chk)
                                                        .on_toggle(move |_, _, cx| {
                                                            let _ = weak_t.update(cx, |this, cx| {
                                                                this.toggle_task(&task_toggle, cx);
                                                            });
                                                        }),
                                                    )
                                            })
                                            .child(
                                                div()
                                                    .w(px(2.0))
                                                    .h(px(13.0))
                                                    .flex_none()
                                                    .rounded(px(1.0))
                                                    .bg(Hsla::from(cal_col)),
                                            )
                                            .child(
                                                div()
                                                    .id(("tasks-edit", tid as u64))
                                                    .debug_selector(move || format!("tasks-edit-{tid}"))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .cursor_pointer()
                                                    .text_size(t.scale.px(12.0))
                                                    .text_color(Hsla::from(if is_cancelled {
                                                        t.muted
                                                    } else {
                                                        t.text
                                                    }))
                                                    .when(is_cancelled, |el| el.line_through())
                                                    .truncate()
                                                    .when(task.can_write, |el| {
                                                        el.on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                                                                this.carry_press = Some(CarryPress {
                                                                    task: task_snap.clone(),
                                                                    origin: ev.position,
                                                                    started_carry: false,
                                                                });
                                                            }),
                                                        )
                                                    })
                                                    .on_click(cx.listener(move |this, _, w, cx| {
                                                        if this.suppress_next_edit_id == Some(tid) {
                                                            this.suppress_next_edit_id = None;
                                                            return;
                                                        }
                                                        this.open_editor(&task_edit, w, cx);
                                                    }))
                                                    .child(SharedString::from(task.summary.clone())),
                                            )
                                            .when(is_in_prog, |el| {
                                                el.child(status_chip("In progress", &t))
                                            })
                                            .when(is_cancelled, |el| {
                                                el.child(status_chip("Cancelled", &t))
                                            })
                                            .when_some(prio_lbl, |el, lvl| {
                                                el.child(
                                                    div()
                                                        .flex_none()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(999.0))
                                                        .border_1()
                                                        .text_size(px(10.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .when(
                                                            lvl == crate::ui::logic::taskdates::PriorityLevel::High,
                                                            |el| {
                                                                el.bg(Hsla::from(t.prio_high))
                                                                    .border_color(Hsla::from(t.prio_high))
                                                                    .text_color(Hsla::from(t.prio_high_ink))
                                                            },
                                                        )
                                                        .when(
                                                            lvl == crate::ui::logic::taskdates::PriorityLevel::Medium,
                                                            |el| {
                                                                el.border_color(Hsla::from(t.prio_medium))
                                                                    .text_color(Hsla::from(t.prio_medium))
                                                            },
                                                        )
                                                        .when(
                                                            lvl == crate::ui::logic::taskdates::PriorityLevel::Low,
                                                            |el| {
                                                                el.border_color(Hsla::from(t.prio_low))
                                                                    .text_color(Hsla::from(t.prio_low))
                                                            },
                                                        )
                                                        .child(lvl.label()),
                                                )
                                            })
                                            .when(task.repeats, |el| {
                                                el.child(
                                                    div()
                                                        .flex_none()
                                                        .text_size(px(11.0))
                                                        .text_color(Hsla::from(t.muted))
                                                        .child("↻"),
                                                )
                                            })
                                            .when(!due_txt.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .flex_none()
                                                        .text_size(px(11.0))
                                                        .text_color(Hsla::from(if overdue {
                                                            t.error
                                                        } else {
                                                            t.muted
                                                        }))
                                                        .child(SharedString::from(due_txt)),
                                                )
                                            })
                                            .when(task.can_write, |el| {
                                                if asking_del {
                                                    el.child(
                                                        Button::new(("t-del-yes", tid as u64), &t)
                                                            .label("Delete?")
                                                            .size(ButtonSize::Xs)
                                                            .variant(ButtonVariant::Danger)
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                this.confirm_delete = ConfirmDelete::None;
                                                                if this
                                                                    .editor
                                                                    .as_ref()
                                                                    .is_some_and(|e| e.task_id == tid)
                                                                {
                                                                    this.editor = None;
                                                                }
                                                                this.store.update(cx, |s, cx| {
                                                                    s.delete_task(tid, cx);
                                                                });
                                                                cx.notify();
                                                            })),
                                                    )
                                                } else {
                                                    el.child(
                                                        Button::new(("t-del-ask", tid as u64), &t)
                                                            .label("×")
                                                            .size(ButtonSize::Xs)
                                                            .variant(ButtonVariant::Ghost)
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                this.confirm_delete =
                                                                    ConfirmDelete::Task(tid);
                                                                cx.notify();
                                                            })),
                                                    )
                                                }
                                            })
                                            .into_any_element()
                                    }))
                                    // Per-list inline "+ Add a task"
                                    .when_some(list_info, |el, l| {
                                        let lid = l.calendar_id;
                                        let is_open_line = self
                                            .new_line
                                            .as_ref()
                                            .is_some_and(|nl| nl.list_id == lid);
                                        if is_open_line {
                                            let nl = self.new_line.as_ref().unwrap();
                                            let df1 = nl.date_field.downgrade();
                                            let tf1 = nl.time_field.downgrade();
                                            let df2 = nl.date_field.downgrade();
                                            let tf2 = nl.time_field.downgrade();
                                            let df3 = nl.date_field.downgrade();
                                            let tf3 = nl.time_field.downgrade();
                                            let df4 = nl.date_field.downgrade();
                                            let tf4 = nl.time_field.downgrade();
                                            let tz1 = tz.clone();
                                            let tz2 = tz.clone();
                                            let tz3 = tz.clone();

                                            el.child(
                                                div()
                                                    .my(px(2.0))
                                                    .p(px(6.0))
                                                    .rounded(px(6.0))
                                                    .bg(Hsla::from(with_alpha(t.text, 0.035)))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .child(nl.summary_input.clone())
                                                            .child(
                                                                Button::new("nl-when-btn", &t)
                                                                    .label("📅")
                                                                    .size(ButtonSize::Xs)
                                                                    .variant(ButtonVariant::Ghost)
                                                                    .active(nl.show_when)
                                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                                        if let Some(ref mut n) = this.new_line {
                                                                            n.show_when = !n.show_when;
                                                                            cx.notify();
                                                                        }
                                                                    })),
                                                            ),
                                                    )
                                                    .when(nl.show_when, |el| {
                                                        el.child(
                                                            div()
                                                                .flex()
                                                                .flex_wrap()
                                                                .gap(px(4.0))
                                                                .child(
                                                                    Button::new("nl-q-t", &t)
                                                                        .label("Today")
                                                                        .size(ButtonSize::Xs)
                                                                        .on_click(move |_, _, cx| {
                                                                            let d = date_input_value_in(
                                                                                quick_due_in(QuickDueKind::Today, crate::now_ms(), &tz1),
                                                                                &tz1,
                                                                            );
                                                                            let _ = df1.update(cx, |df, cx| df.set_value(d, cx));
                                                                            let _ = tf1.update(cx, |tf, cx| tf.set_value("", cx));
                                                                        }),
                                                                )
                                                                .child(
                                                                    Button::new("nl-q-tm", &t)
                                                                        .label("Tomorrow")
                                                                        .size(ButtonSize::Xs)
                                                                        .on_click(move |_, _, cx| {
                                                                            let d = date_input_value_in(
                                                                                quick_due_in(QuickDueKind::Tomorrow, crate::now_ms(), &tz2),
                                                                                &tz2,
                                                                            );
                                                                            let _ = df2.update(cx, |df, cx| df.set_value(d, cx));
                                                                            let _ = tf2.update(cx, |tf, cx| tf.set_value("", cx));
                                                                        }),
                                                                )
                                                                .child(
                                                                    Button::new("nl-q-nw", &t)
                                                                        .label("Next week")
                                                                        .size(ButtonSize::Xs)
                                                                        .on_click(move |_, _, cx| {
                                                                            let d = date_input_value_in(
                                                                                quick_due_in(QuickDueKind::NextWeek, crate::now_ms(), &tz3),
                                                                                &tz3,
                                                                            );
                                                                            let _ = df3.update(cx, |df, cx| df.set_value(d, cx));
                                                                            let _ = tf3.update(cx, |tf, cx| tf.set_value("", cx));
                                                                        }),
                                                                )
                                                                .child(
                                                                    Button::new("nl-q-clr", &t)
                                                                        .label("Clear")
                                                                        .size(ButtonSize::Xs)
                                                                        .variant(ButtonVariant::Ghost)
                                                                        .on_click(move |_, _, cx| {
                                                                            let _ = df4.update(cx, |df, cx| df.set_value("", cx));
                                                                            let _ = tf4.update(cx, |tf, cx| tf.set_value("", cx));
                                                                        }),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_wrap()
                                                                .gap(px(6.0))
                                                                .child(nl.date_field.clone())
                                                                .child(nl.time_field.clone()),
                                                        )
                                                    }),
                                            )
                                        } else {
                                            el.child(
                                                div().pl(px(30.0)).py(px(2.0)).child(
                                                    Button::new(("nl-add-btn", lid as u64), &t)
                                                        .label("+ Add a task")
                                                        .size(ButtonSize::Xs)
                                                        .variant(ButtonVariant::Ghost)
                                                        .on_click(cx.listener(move |this, _, w, cx| {
                                                            this.open_new_line(lid, w, cx);
                                                        })),
                                                ),
                                            )
                                        }
                                    })
                            }))
                            // New list creation row in By list mode
                            .when(self.grouping == TaskGrouping::List, |el| {
                                if matches!(
                                    self.list_naming.as_ref().map(|n| n.target),
                                    Some(ListNamingTarget::New)
                                ) {
                                    let inp = self.list_naming.as_ref().unwrap().input.clone();
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(6.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(div().flex_1().min_w_0().child(inp))
                                            .child(
                                                Button::new("new-list-create", &t)
                                                    .label("Create")
                                                    .size(ButtonSize::Xs)
                                                    .variant(ButtonVariant::Primary)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.save_list_name(cx);
                                                    })),
                                            )
                                            .child(
                                                Button::new("new-list-cancel", &t)
                                                    .label("Cancel")
                                                    .size(ButtonSize::Xs)
                                                    .variant(ButtonVariant::Ghost)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.list_naming = None;
                                                        cx.notify();
                                                    })),
                                            ),
                                    )
                                } else {
                                    el.child(
                                        div().px(px(6.0)).py(px(4.0)).child(
                                            Button::new("tasks-new-list-btn", &t)
                                                .label("+ New list")
                                                .size(ButtonSize::Xs)
                                                .variant(ButtonVariant::Ghost)
                                                .on_click(cx.listener(|this, _, w, cx| {
                                                    this.start_new_list(w, cx);
                                                })),
                                        ),
                                    )
                                }
                            })
                            // Done today section
                            .when(!done_today.is_empty(), |el| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .pt(px(10.0))
                                        .pb(px(4.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(7.0))
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(Hsla::from(t.text))
                                                .child("DONE TODAY"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(Hsla::from(t.muted))
                                                .child(SharedString::from(format!(
                                                    "{}",
                                                    done_today.len()
                                                ))),
                                        ),
                                )
                                .children(done_today.iter().map(|task| {
                                    self.render_done_row(task, false, now_ms, date_fmt, &tz, cx)
                                }))
                            })
                            // Earlier done tasks section + search_done_tasks
                            .when(!lists.is_empty() || self.earlier_open, |el| {
                                el.child(
                                    div().px(px(4.0)).pt(px(8.0)).child(
                                        Button::new("tasks-earlier-toggle", &t)
                                            .label(if self.earlier_open {
                                                "Hide earlier done tasks"
                                            } else {
                                                "Show earlier done tasks"
                                            })
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.earlier_open = !this.earlier_open;
                                                if this.earlier_open {
                                                    this.load_earlier(30, 0, cx);
                                                } else {
                                                    this.earlier_query.clear();
                                                    this.earlier_input
                                                        .update(cx, |inp, cx| inp.set_value("", cx));
                                                    this.earlier_rows = None;
                                                }
                                                cx.notify();
                                            })),
                                    ),
                                )
                            })
                            .when(self.earlier_open, |el| {
                                let rows_opt = self
                                    .earlier_rows
                                    .as_ref()
                                    .map(|rs| rs.iter().map(clone_task_vm).collect::<Vec<_>>());
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .pt(px(6.0))
                                        .pb(px(4.0))
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.text))
                                        .child("DONE EARLIER"),
                                )
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .pb(px(6.0))
                                        .child(self.earlier_input.clone()),
                                )
                                .when(rows_opt.is_none(), |el| {
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(4.0))
                                            .text_size(px(11.5))
                                            .text_color(Hsla::from(t.muted))
                                            .child("Loading…"),
                                    )
                                })
                                .when_some(rows_opt, |el, rows| {
                                    let count_loaded = rows.len();
                                    let empty_msg = if self.earlier_query.trim().is_empty() {
                                        "Nothing done before today."
                                    } else {
                                        "No done tasks match."
                                    };
                                    el.when(rows.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(4.0))
                                                .text_size(px(11.5))
                                                .text_color(Hsla::from(t.muted))
                                                .child(empty_msg),
                                        )
                                    })
                                    .children(rows.iter().map(|task| {
                                        self.render_done_row(
                                            task, true, now_ms, date_fmt, &tz, cx,
                                        )
                                    }))
                                    .when(self.earlier_more, |el| {
                                        el.child(
                                            div().px(px(4.0)).pt(px(4.0)).child(
                                                Button::new("tasks-earlier-more", &t)
                                                    .label("Show more")
                                                    .size(ButtonSize::Xs)
                                                    .variant(ButtonVariant::Ghost)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.load_earlier(30, count_loaded, cx);
                                                    })),
                                            ),
                                        )
                                    })
                                })
                            })
                        },
                    ),
            )
            // Drag & keyboard resizable divider on right edge
            .child(
                div()
                    .id("tasks-resize-handle")
                    .debug_selector(|| "tasks-resize-handle".into())
                    .track_focus(&self.resize_focus)
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(0.0))
                    .w(px(8.0))
                    .cursor_col_resize()
                    .hover(|s| s.bg(Hsla::from(with_alpha(t.accent, 0.35))))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                            this.resize_focus.focus(window, cx);
                            let start_w = this.store.read(cx).tasks_width;
                            this.resize_drag = Some(ResizeDrag {
                                origin_x: f32::from(ev.position.x) as f64,
                                start_width: start_w,
                            });
                            cx.notify();
                            cx.stop_propagation();
                        }),
                    )
                    .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _window, cx| {
                        if ev.click_count() >= 2 {
                            this.set_width(TASKS_WIDTH_DEFAULT, true, cx);
                        }
                    }))
                    .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                        let step = if ev.keystroke.modifiers.shift { 32 } else { 8 };
                        let cur = this.store.read(cx).tasks_width;
                        match ev.keystroke.key.as_str() {
                            "left" => {
                                this.set_width(cur - step, true, cx);
                                cx.stop_propagation();
                            }
                            "right" => {
                                this.set_width(cur + step, true, cx);
                                cx.stop_propagation();
                            }
                            "home" => {
                                this.set_width(TASKS_WIDTH_MIN, true, cx);
                                cx.stop_propagation();
                            }
                            "end" => {
                                this.set_width(TASKS_WIDTH_MAX, true, cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    })),
            )
    }
}

fn status_chip(label: &str, t: &crate::ui::theme_gpui::ThemeTokens) -> impl IntoElement {
    div()
        .flex_none()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(999.0))
        .border_1()
        .border_color(Hsla::from(with_alpha(t.muted, 0.45)))
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(Hsla::from(t.muted))
        .child(SharedString::from(label.to_string()))
}
