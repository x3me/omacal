use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::backend::import::Planned;
use crate::ui::components::{Button, ButtonSize, ButtonVariant, Select, SelectOption};
use crate::ui::logic::format::{
    file_name, format_clock_in, format_date_with_weekday, plan_summary, writable_calendars,
};
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

pub struct ImportPanelView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    path: String,
    calendar_select: Entity<Select<i64>>,
    calendar_id: Option<i64>,
    plan: Option<Vec<Planned>>,
    busy: bool,
    error: Option<String>,
    _sub: Subscription,
}

impl ImportPanelView {
    pub fn new(
        store: Entity<CalendarStore>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (t, calendars) = {
            let s = store.read(cx);
            (s.tokens.clone(), s.calendars.clone())
        };
        let options = writable_calendars(&calendars);
        let initial_id = options.first().map(|c| c.id);
        let cal_opts: Vec<SelectOption<i64>> = options
            .into_iter()
            .map(|c| SelectOption {
                value: c.id,
                label: SharedString::from(c.summary.clone()),
            })
            .collect();

        let weak = cx.weak_entity();
        let calendar_select = cx.new(|cx| {
            Select::new(cal_opts, initial_id.unwrap_or(0), &t, cx)
                .min_width(220.0)
                .on_change(move |id, _, cx| {
                    let id = *id;
                    let _ = weak.update(cx, |this, cx| {
                        this.calendar_id = Some(id);
                        this.replan(cx);
                    });
                })
        });

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let mut me = Self {
            store: store.clone(),
            focus_handle,
            path,
            calendar_select,
            calendar_id: initial_id,
            plan: None,
            busy: false,
            error: None,
            _sub: cx.observe(&store, |this, store, cx| {
                let t = store.read(cx).tokens.clone();
                this.calendar_select
                    .update(cx, |s, cx| s.set_tokens(t, cx));
                cx.notify();
            }),
        };
        me.replan(cx);
        me
    }

    fn replan(&mut self, cx: &mut Context<Self>) {
        let Some(cal_id) = self.calendar_id else {
            return;
        };
        self.plan = None;
        self.error = None;
        let path = self.path.clone();
        let weak = cx.weak_entity();
        self.store.update(cx, |s, cx| {
            s.plan_ics_import(
                cal_id,
                path,
                move |_, res, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        match res {
                            Ok(p) => this.plan = Some(p),
                            Err(e) => this.error = Some(e),
                        }
                        cx.notify();
                    });
                },
                cx,
            );
        });
    }

    fn run_import(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(cal_id) = self.calendar_id else {
            return;
        };
        let importing = self
            .plan
            .as_ref()
            .map(|p| {
                p.iter()
                    .filter(|x| matches!(x, Planned::Import { .. }))
                    .count()
            })
            .unwrap_or(0);
        if importing == 0 {
            return;
        }
        self.busy = true;
        self.error = None;
        let path = self.path.clone();
        let weak = cx.weak_entity();
        self.store.update(cx, |s, cx| {
            s.run_ics_import(
                cal_id,
                path,
                move |store, res, cx| match res {
                    Ok(report) => {
                        store.overlays.retain(|o| !matches!(o, OverlayLayer::ImportPanel { .. }));
                        store.load_active_view(cx);
                        store.sync_now(Some(cal_id), cx);
                        let msg = if report.skipped.is_empty() {
                            format!(
                                "Imported {} event{}",
                                report.imported,
                                if report.imported == 1 { "" } else { "s" }
                            )
                        } else {
                            format!(
                                "Imported {}, skipped {}",
                                report.imported,
                                report.skipped.len()
                            )
                        };
                        store.push_toast(msg, None);
                    }
                    Err(e) => {
                        let _ = weak.update(cx, |this, cx| {
                            this.busy = false;
                            this.error = Some(e);
                            cx.notify();
                        });
                    }
                },
                cx,
            );
        });
        cx.notify();
    }

    fn close(&self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::ImportPanel { .. }));
            cx.notify();
        });
    }
}

impl Focusable for ImportPanelView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ImportPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, date_fmt, time_fmt, tz) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.date_format,
                s.time_format,
                s.tz(),
            )
        };

        let arriving: Vec<_> = self
            .plan
            .as_ref()
            .map(|p| {
                p.iter()
                    .filter_map(|x| match x {
                        Planned::Import {
                            summary,
                            start_ms,
                            all_day,
                            date,
                            repeat,
                            ..
                        } => Some((
                            summary.clone(),
                            *start_ms,
                            *all_day,
                            date.clone(),
                            repeat.clone(),
                        )),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let skipped: Vec<_> = self
            .plan
            .as_ref()
            .map(|p| {
                p.iter()
                    .filter_map(|x| match x {
                        Planned::Skip { summary, reason } => {
                            Some((summary.clone(), reason.clone()))
                        }
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let importing = arriving.len();

        let dialog = div()
            .id("import-panel-dialog")
            .debug_selector(|| "import-panel-dialog".into())
            .track_focus(&self.focus_handle)
            .w(px(460.0))
            .max_h(px(620.0))
            .rounded(px(12.0))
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
                    0.55,
                )),
                offset: gpui::point(px(0.0), px(18.0)),
                blur_radius: px(48.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "enter"
                    && !ev.keystroke.modifiers.shift
                    && !ev.keystroke.modifiers.alt
                    && !ev.keystroke.modifiers.control
                    && !ev.keystroke.modifiers.secondary(cx)
                {
                    this.run_import(cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .px(px(18.0))
                    .pt(px(16.0))
                    .pb(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(t.scale.px(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Hsla::from(t.text))
                            .child("Import events"),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(Hsla::from(t.muted))
                            .child(SharedString::from(file_name(&self.path).to_string())),
                    ),
            )
            .when(self.calendar_id.is_none(), |el| {
                el.child(
                    div()
                        .px(px(18.0))
                        .pb(px(10.0))
                        .text_size(px(12.5))
                        .text_color(Hsla::from(t.muted))
                        .child("No calendar here can be written to."),
                )
            })
            .when(self.calendar_id.is_some(), |el| {
                el.child(
                    div()
                        .px(px(18.0))
                        .pb(px(10.0))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(Hsla::from(t.muted))
                                .child("Into"),
                        )
                        .child(self.calendar_select.clone()),
                )
            })
            .child(
                div()
                    .id("import-panel-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(18.0))
                    .pb(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when_some(self.error.clone(), |el, err| {
                        el.child(
                            div()
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(Hsla::from(t.error_wash()))
                                .text_size(px(12.0))
                                .text_color(Hsla::from(t.error))
                                .child(SharedString::from(err)),
                        )
                    })
                    .when(
                        self.error.is_none() && self.plan.is_none() && self.calendar_id.is_some(),
                        |el| {
                            el.child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(Hsla::from(t.muted))
                                    .child("Reading…"),
                            )
                        },
                    )
                    .when_some(self.plan.as_ref(), |el, plan| {
                        el.child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Hsla::from(t.text))
                                .child(SharedString::from(plan_summary(plan))),
                        )
                        .when(!arriving.is_empty(), |el| {
                            el.child(
                                    div()
                                        .id("import-panel-arriving")
                                        .max_h(px(200.0))
                                        .overflow_y_scroll()
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(Hsla::from(t.hairline))
                                    .bg(Hsla::from(with_alpha(t.text, 0.03)))
                                    .flex()
                                    .flex_col()
                                    .children(arriving.into_iter().enumerate().map(
                                        |(i, (summary, start_ms, all_day, date_opt, repeat))| {
                                            let when_str = if all_day {
                                                if let Some(d_str) = date_opt {
                                                    if let Ok(d) = d_str.parse::<jiff::civil::Date>() {
                                                        if let Ok(z) = d.at(0, 0, 0, 0).to_zoned(tz.clone()) {
                                                            format_date_with_weekday(z.timestamp().as_millisecond(), date_fmt, &tz)
                                                        } else {
                                                            d_str
                                                        }
                                                    } else {
                                                        d_str
                                                    }
                                                } else {
                                                    format_date_with_weekday(start_ms, date_fmt, &tz)
                                                }
                                            } else {
                                                format!(
                                                    "{} · {}",
                                                    format_date_with_weekday(start_ms, date_fmt, &tz),
                                                    format_clock_in(start_ms, time_fmt, &tz)
                                                )
                                            };
                                            div()
                                                .px(px(10.0))
                                                .py(px(7.0))
                                                .when(i > 0, |el| {
                                                    el.border_t_1().border_color(Hsla::from(t.hairline))
                                                })
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(12.5))
                                                        .text_color(Hsla::from(t.text))
                                                        .child(SharedString::from(summary)),
                                                )
                                                .child(
                                                    div()
                                                        .flex_none()
                                                        .text_size(px(11.5))
                                                        .text_color(Hsla::from(t.muted))
                                                        .child(SharedString::from(when_str)),
                                                )
                                                .when_some(repeat, |el, rep| {
                                                    el.child(
                                                        div()
                                                            .flex_none()
                                                            .px(px(7.0))
                                                            .py(px(1.0))
                                                            .rounded(px(999.0))
                                                            .bg(Hsla::from(with_alpha(t.accent, 0.12)))
                                                            .text_size(px(10.5))
                                                            .text_color(Hsla::from(t.muted))
                                                            .child(SharedString::from(rep)),
                                                    )
                                                })
                                        },
                                    )),
                            )
                        })
                        .when(!skipped.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Hsla::from(t.muted))
                                    .child("SKIPPED"),
                            )
                            .child(
                                    div()
                                        .id("import-panel-skipped")
                                        .max_h(px(160.0))
                                        .overflow_y_scroll()
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(Hsla::from(t.hairline))
                                    .bg(Hsla::from(with_alpha(t.text, 0.03)))
                                    .flex()
                                    .flex_col()
                                    .children(skipped.into_iter().enumerate().map(
                                        |(i, (summary, reason))| {
                                            div()
                                                .px(px(10.0))
                                                .py(px(7.0))
                                                .when(i > 0, |el| {
                                                    el.border_t_1().border_color(Hsla::from(t.hairline))
                                                })
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .text_color(Hsla::from(t.text))
                                                        .child(SharedString::from(summary)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(Hsla::from(t.muted))
                                                        .child(SharedString::from(reason)),
                                                )
                                        },
                                    )),
                            )
                        })
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(Hsla::from(t.muted))
                                .child("Guests are never invited by an import."),
                        )
                    }),
            )
            .child(
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(Hsla::from(t.hairline))
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .child(
                        Button::new("import-cancel-btn", &t)
                            .label("Cancel")
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Ghost)
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("import-go-btn", &t)
                            .label(if self.busy {
                                "Importing…".into()
                            } else {
                                format!("Import {importing} [Enter]")
                            })
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Primary)
                            .disabled(self.busy || importing == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.run_import(cx))),
                    ),
            );

        div()
            .id("import-panel-backdrop")
            .absolute()
            .inset_0()
            .bg(Hsla::from(with_alpha(t.bg, 0.48)))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close(cx);
                    cx.stop_propagation();
                }),
            )
            .child(dialog)
            .into_any_element()
    }
}
