use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};
use omacal_core::search::{Field, Hit};

use crate::backend::cli::TaskHit;
use crate::ui::components::TextInput;
use super::drag_rect_fallback;
use crate::ui::logic::format::format_date_with_weekday;
use crate::ui::logic::views::View;
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;
use crate::ui::views::open_occurrence;

#[derive(Clone)]
pub enum SearchPick {
    Event(Hit),
    Task(TaskHit),
}

pub struct SearchOverlayView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    input: Entity<TextInput>,
    query: String,
    active: isize,
    _sub: Subscription,
}

impl SearchOverlayView {
    pub fn new(
        store: Entity<CalendarStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = store.read(cx).tokens.clone();
        let weak_chg = cx.weak_entity();
        let input = cx.new(|cx| {
            TextInput::new("", "Search events and tasks", &t, cx).on_change(move |txt, _, cx| {
                let q = txt.to_string();
                let _ = weak_chg.update(cx, |this, cx| {
                    this.query = q.clone();
                    this.active = -1;
                    this.store.update(cx, |s, cx| {
                        if q.trim().is_empty() {
                            s.last_search_results = None;
                        }
                        s.run_search(q, cx);
                    });
                    cx.notify();
                });
            })
        });
        input.update(cx, |inp, cx| inp.focus(window, cx));

        Self {
            store: store.clone(),
            focus_handle: cx.focus_handle(),
            input,
            query: String::new(),
            active: -1,
            _sub: cx.observe(&store, |this, store, cx| {
                let t = store.read(cx).tokens.clone();
                this.input.update(cx, |inp, cx| inp.set_tokens(t, cx));
                cx.notify();
            }),
        }
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::SearchOverlay));
            cx.notify();
        });
    }

    fn pick(&self, pick: SearchPick, window: &Window, cx: &mut Context<Self>) {
        let anchor = drag_rect_fallback(window);
        match pick {
            SearchPick::Event(hit) => {
                self.store.update(cx, |s, cx| {
                    s.overlays
                        .retain(|o| !matches!(o, OverlayLayer::SearchOverlay));
                    let tz = s.tz();
                    let day_ms = if let Some(ref ymd) = hit.all_day_date {
                        ymd.parse::<jiff::civil::Date>()
                            .ok()
                            .and_then(|d| d.at(0, 0, 0, 0).to_zoned(tz.clone()).ok())
                            .map_or(hit.start_ms, |z| z.timestamp().as_millisecond())
                    } else {
                        super::super::logic::format::zoned_at(hit.start_ms, &tz)
                            .date()
                            .at(0, 0, 0, 0)
                            .to_zoned(tz)
                            .map_or(hit.start_ms, |z| z.timestamp().as_millisecond())
                    };
                    s.anchor_ms = day_ms;
                    if !s.view.is_listable() {
                        s.switch_view(View::Week);
                    }
                    s.load_active_view(cx);
                    cx.notify();
                });
                open_occurrence(
                    &self.store,
                    hit.event_id,
                    hit.start_ms,
                    hit.end_ms,
                    anchor,
                    Vec::new(),
                    false,
                    cx,
                );
            }
            SearchPick::Task(task) => {
                self.store.update(cx, |s, cx| {
                    s.overlays
                        .retain(|o| !matches!(o, OverlayLayer::SearchOverlay));
                    s.tasks_open = true;
                    s.focus_task_id = Some(task.id);
                    s.refresh_tasks(cx);
                    cx.notify();
                });
            }
        }
    }
}

impl Focusable for SearchOverlayView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SearchOverlayView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, results_opt, date_fmt, tz) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.last_search_results.clone(),
                s.date_format,
                s.tz(),
            )
        };

        let unasked = self.query.trim().is_empty()
            || results_opt.as_ref().is_some_and(|r| r.term.is_empty());
        let events = if unasked {
            Vec::new()
        } else {
            results_opt.as_ref().map(|r| r.events.clone()).unwrap_or_default()
        };
        let tasks = if unasked {
            Vec::new()
        } else {
            results_opt.as_ref().map(|r| r.tasks.clone()).unwrap_or_default()
        };
        let by_place = results_opt
            .as_ref()
            .is_some_and(|r| r.field == Field::Location);
        let term = results_opt
            .as_ref()
            .map(|r| r.term.clone())
            .unwrap_or_else(|| self.query.trim().to_string());

        let mut picks: Vec<SearchPick> = Vec::with_capacity(events.len() + tasks.len());
        for h in &events {
            picks.push(SearchPick::Event(h.clone()));
        }
        for tk in &tasks {
            picks.push(SearchPick::Task(tk.clone()));
        }

        let has_events = !events.is_empty();
        let has_tasks = !tasks.is_empty();
        let sectioned = has_events && has_tasks;

        let hit_day_ms = |h: &Hit| -> i64 {
            if let Some(ref d_str) = h.all_day_date {
                if let Ok(d) = d_str.parse::<jiff::civil::Date>() {
                    if let Ok(z) = d.at(0, 0, 0, 0).to_zoned(tz.clone()) {
                        return z.timestamp().as_millisecond();
                    }
                }
            }
            h.start_ms
        };

        let active = self.active;
        let picks_for_key = picks.clone();

        let panel = div()
            .id("search-overlay-dialog")
            .debug_selector(|| "search-overlay-dialog".into())
            .track_focus(&self.focus_handle)
            .w(px(420.0))
            .max_h(px(520.0))
            .rounded(px(10.0))
            .bg(Hsla::from(t.surface))
            .border_1()
            .border_color(Hsla::from(t.hairline))
            .shadow(vec![gpui::BoxShadow {
                color: Hsla::from(with_alpha(
                    gpui::Rgba {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    },
                    0.5,
                )),
                offset: gpui::point(px(0.0), px(12.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let len = picks_for_key.len();
                match ev.keystroke.key.as_str() {
                    "down" if len > 0 => {
                        this.active = (this.active + 1).min(len as isize - 1);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "up" if len > 0 => {
                        this.active = (this.active - 1).max(0);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "enter" if len > 0 => {
                        let idx = this.active.max(0) as usize;
                        if let Some(p) = picks_for_key.get(idx).cloned() {
                            this.pick(p, window, cx);
                        }
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("search-overlay-input")
                    .debug_selector(|| "search-overlay-input".into())
                    .p(px(10.0))
                    .border_b_1()
                    .border_color(Hsla::from(t.hairline))
                    .child(self.input.clone()),
            )
            .when(unasked, |el| {
                el.child(
                    div()
                        .px(px(14.0))
                        .py(px(10.0))
                        .text_size(px(11.5))
                        .text_color(Hsla::from(t.muted))
                        .child("Type location: to search by place, as in location: office."),
                )
            })
            .when(!unasked && !has_events && !has_tasks, |el| {
                let msg = if by_place {
                    format!("No event’s location matches “{term}”.")
                } else {
                    format!("Nothing matches “{term}”.")
                };
                el.child(
                    div()
                        .px(px(14.0))
                        .py(px(10.0))
                        .text_size(px(11.5))
                        .text_color(Hsla::from(t.muted))
                        .child(SharedString::from(msg)),
                )
            })
            .when(!unasked && (has_events || has_tasks), |el| {
                el.child(
                    div()
                        .id("search-results-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .when(has_events, |el| {
                            el.when(sectioned, |el| {
                                el.child(
                                    div()
                                        .px(px(14.0))
                                        .pt(px(8.0))
                                        .pb(px(2.0))
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.muted))
                                        .child("EVENTS"),
                                )
                            })
                            .child(div().p(px(4.0)).flex().flex_col().children(
                                events.iter().enumerate().map(|(i, h)| {
                                    let is_act = active == i as isize;
                                    let when_str =
                                        format_date_with_weekday(hit_day_ms(h), date_fmt, &tz);
                                    let sub = if by_place {
                                        if let Some(ref loc) = h.location {
                                            format!("{when_str} · {loc}")
                                        } else {
                                            when_str
                                        }
                                    } else {
                                        when_str
                                    };
                                    let h_pick = h.clone();
                                    div()
                                        .id(("search-hit", i))
                                        .debug_selector(move || format!("search-hit-{i}"))
                                        .w_full()
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .rounded(px(6.0))
                                        .cursor_pointer()
                                        .when(is_act, |el| {
                                            el.bg(Hsla::from(with_alpha(t.text, 0.08)))
                                        })
                                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.07))))
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.0))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.pick(SearchPick::Event(h_pick.clone()), w, cx);
                                        }))
                                        .child(
                                            div()
                                                .text_size(t.scale.px(12.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(Hsla::from(t.text))
                                                .child(SharedString::from(h.title.clone())),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(Hsla::from(t.muted))
                                                .child(SharedString::from(sub)),
                                        )
                                }),
                            ))
                        })
                        .when(has_tasks, |el| {
                            let ev_len = events.len();
                            el.when(sectioned, |el| {
                                el.child(
                                    div()
                                        .border_t_1()
                                        .border_color(Hsla::from(t.hairline))
                                        .px(px(14.0))
                                        .pt(px(8.0))
                                        .pb(px(2.0))
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.muted))
                                        .child("TASKS"),
                                )
                            })
                            .child(div().p(px(4.0)).flex().flex_col().children(
                                tasks.iter().enumerate().map(|(i, tk)| {
                                    let idx = ev_len + i;
                                    let is_act = active == idx as isize;
                                    let when_str = match tk.due_ms {
                                        None => "No date".to_string(),
                                        Some(ms) => format_date_with_weekday(ms, date_fmt, &tz),
                                    };
                                    let sub = format!("{when_str} · {}", tk.list);
                                    let t_pick = tk.clone();
                                    div()
                                        .id(("search-hit", idx))
                                        .debug_selector(move || format!("search-hit-{idx}"))
                                        .w_full()
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .rounded(px(6.0))
                                        .cursor_pointer()
                                        .when(is_act, |el| {
                                            el.bg(Hsla::from(with_alpha(t.text, 0.08)))
                                        })
                                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.07))))
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.0))
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.pick(SearchPick::Task(t_pick.clone()), w, cx);
                                        }))
                                        .child(
                                            div()
                                                .text_size(t.scale.px(12.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(Hsla::from(t.text))
                                                .child(SharedString::from(tk.summary.clone())),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(Hsla::from(t.muted))
                                                .child(SharedString::from(sub)),
                                        )
                                }),
                            ))
                        }),
                )
            });

        div()
            .id("search-overlay-backdrop")
            .absolute()
            .inset_0()
            .pt(px(84.0))
            .flex()
            .justify_center()
            .items_start()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close(cx);
                    cx.stop_propagation();
                }),
            )
            .child(panel)
            .into_any_element()
    }
}
