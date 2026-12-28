use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::backend::settings::DateFormat;
use crate::ui::components::{Button, ButtonSize, ButtonVariant, TextInput};
use crate::ui::logic::eventform::{to_event_input_in, EventFormResult, Scope, SendUpdates};
use crate::ui::logic::format::offerable_calendar_id;
use crate::ui::logic::quickevent::{
    parse_quick_event_in, quick_preview_rows_in, DateOrder, QuickEventContext, QuickEventResult,
    QUICK_EVENT_EXAMPLES,
};
use crate::ui::state::{CalendarStore, FormRequest, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

pub struct QuickEventModalView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    edit_btn_focus: FocusHandle,
    input: Entity<TextInput>,
    line: String,
    now_ms: i64,
    anchor_day_ms: i64,
    _sub: Subscription,
}

impl QuickEventModalView {
    pub fn new(
        store: Entity<CalendarStore>,
        now_ms: i64,
        anchor_day_ms: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = store.read(cx).tokens.clone();
        let weak_chg = cx.weak_entity();
        let weak_sub = cx.weak_entity();
        let input = cx.new(|cx| {
            TextInput::new(
                "",
                "30 min at 2pm Meet with Tim invite tim@example.com",
                &t,
                cx,
            )
            .on_change(move |txt, _, cx| {
                let s = txt.to_string();
                let _ = weak_chg.update(cx, |this, cx| {
                    this.line = s;
                    cx.notify();
                });
            })
            .on_submit(move |_, cx| {
                let _ = weak_sub.update(cx, |this, cx| {
                    this.create(cx);
                });
            })
        });
        input.update(cx, |inp, cx| inp.focus(window, cx));

        Self {
            store: store.clone(),
            focus_handle: cx.focus_handle(),
            edit_btn_focus: cx.focus_handle(),
            input,
            line: String::new(),
            now_ms,
            anchor_day_ms,
            _sub: cx.observe(&store, |this, store, cx| {
                let t = store.read(cx).tokens.clone();
                this.input.update(cx, |inp, cx| inp.set_tokens(t, cx));
                cx.notify();
            }),
        }
    }

    fn parsed(&self, cx: &App) -> QuickEventResult {
        let s = self.store.read(cx);
        let tz = s.tz();
        let cal_id = offerable_calendar_id(s.default_calendar_id, &s.calendars);
        let date_order = match s.date_format {
            DateFormat::Dmy | DateFormat::LongDmy => DateOrder::Dmy,
            _ => DateOrder::Mdy,
        };
        let ctx = QuickEventContext {
            now_ms: self.now_ms,
            anchor_day_ms: self.anchor_day_ms,
            calendar_id: cal_id,
            default_duration_minutes: i64::from(s.default_event_duration_minutes),
            calendars: s.calendars.clone(),
            date_order,
        };
        parse_quick_event_in(&self.line, &ctx, &tz)
    }

    fn create(&self, cx: &mut Context<Self>) {
        let res = self.parsed(cx);
        if !res.ready {
            return;
        }
        let Some(cal_id) = res.value.calendar_id else {
            return;
        };
        let guests = res.value.guests.len();
        self.store.update(cx, |s, cx| {
            let tz = s.tz();
            let zone = s.effective_timezone.clone();
            let fields = to_event_input_in(&res.value, &res.baseline, &zone, &tz);
            let form_res = EventFormResult {
                calendar_id: cal_id,
                scope: Scope::This,
                fields,
                value: res.value,
                notify: if guests > 0 {
                    SendUpdates::All
                } else {
                    SendUpdates::None
                },
            };
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::QuickEventModal { .. }));
            s.commit_create_event(form_res, cx);
            cx.notify();
        });
    }

    fn continue_editing(&self, cx: &mut Context<Self>) {
        if self.line.trim().is_empty() {
            return;
        }
        let res = self.parsed(cx);
        self.store.update(cx, |s, cx| {
            let val = res.value;
            let initial = val.clone();
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::QuickEventModal { .. }));
            s.push_overlay(OverlayLayer::EventForm(FormRequest {
                value: val,
                initial,
                editing: None,
            }));
            cx.notify();
        });
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::QuickEventModal { .. }));
            cx.notify();
        });
    }

    fn apply_example(&mut self, example: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.line = example.to_string();
        self.input.update(cx, |inp, cx| {
            inp.set_value(example.to_string(), cx);
            inp.focus(window, cx);
        });
        cx.notify();
    }
}

impl Focusable for QuickEventModalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for QuickEventModalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, calendars, date_fmt, time_fmt, tz) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.calendars.clone(),
                s.date_format,
                s.time_format,
                s.tz(),
            )
        };
        let parsed = self.parsed(cx);
        let rows = quick_preview_rows_in(&parsed, &calendars, date_fmt, time_fmt, &tz);
        let guests = parsed.value.guests.len();
        let is_empty = self.line.trim().is_empty();
        let create_label = if guests > 0 {
            format!(
                "Create & send {guests} invite{}",
                if guests == 1 { "" } else { "s" }
            )
        } else {
            "Create event".to_string()
        };

        let dialog = div()
            .id("quick-event-dialog")
            .debug_selector(|| "quick-event-dialog".into())
            .track_focus(&self.focus_handle)
            .w(px(580.0))
            .max_w(px(620.0))
            .max_h(px(640.0))
            .overflow_y_scroll()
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
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let m = &ev.keystroke.modifiers;
                if ev.keystroke.key == "tab"
                    && !m.shift
                    && !m.alt
                    && !m.control
                    && !m.secondary(cx)
                    && !this.line.trim().is_empty()
                {
                    this.edit_btn_focus.focus(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "enter"
                    && !m.shift
                    && !m.alt
                    && !m.control
                    && !m.secondary(cx)
                {
                    this.create(cx);
                    cx.stop_propagation();
                }
            }))
            // Header
            .child(
                div()
                    .px(px(18.0))
                    .pt(px(16.0))
                    .pb(px(12.0))
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(t.scale.px(17.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Hsla::from(t.text))
                                    .child("Quick add"),
                            )
                            .child(
                                div()
                                    .text_size(t.scale.px(12.5))
                                    .text_color(Hsla::from(t.muted))
                                    .child("Say what, when, how long, and who to invite — in any order."),
                            ),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(Hsla::from(t.hairline))
                            .text_size(px(11.0))
                            .text_color(Hsla::from(t.muted))
                            .child("Q"),
                    ),
            )
            // Input
            .child(
                div()
                    .id("quick-event-input")
                    .debug_selector(|| "quick-event-input".into())
                    .mx(px(14.0))
                    .child(self.input.clone()),
            )
            // Examples or live parsed interpretation
            .when(is_empty, |el| {
                el.child(
                    div()
                        .px(px(18.0))
                        .pt(px(10.0))
                        .pb(px(14.0))
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Hsla::from(t.muted))
                                .child("TRY ONE"),
                        )
                        .children(QUICK_EVENT_EXAMPLES.iter().enumerate().map(|(i, &ex)| {
                            Button::new(("qe-ex", i), &t)
                                .label(ex)
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Ghost)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_example(ex, window, cx);
                                }))
                        }))
                        .child(
                            div()
                                .mt(px(6.0))
                                .text_size(px(11.0))
                                .text_color(Hsla::from(t.muted))
                                .child("Dates: tomorrow, Fri, Aug 30 · Time: 2p, 14:00, 2–3:30pm · Repeat: MWF, TTh, every Tue · End: until Sep 30, for 10 occurrences · Place: at Cafe Central, loc:\"Room 4\" · Extras: +meet, cal:Work"),
                        ),
                )
            })
            .when(!is_empty, |el| {
                el.child(
                    div()
                        .id("quick-event-preview")
                        .debug_selector(|| "quick-event-preview".into())
                        .px(px(18.0))
                        .pt(px(10.0))
                        .pb(px(14.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .when(!parsed.islands.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .mr(px(3.0))
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(Hsla::from(t.muted))
                                            .child("MATCHED"),
                                    )
                                    .children(parsed.islands.iter().enumerate().map(|(ii, isl)| {
                                        div()
                                            .id(("qe-island", ii))
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded(px(999.0))
                                            .bg(Hsla::from(with_alpha(t.accent, 0.12)))
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(Hsla::from(t.muted))
                                            .child(SharedString::from(isl.text.clone()))
                                    })),
                            )
                        })
                        .child(
                            div()
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(Hsla::from(t.hairline))
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .children(rows.into_iter().enumerate().map(|(ri, row)| {
                                    div()
                                        .px(px(9.0))
                                        .py(px(6.0))
                                        .when(ri > 0, |el| {
                                            el.border_t_1().border_color(Hsla::from(t.hairline))
                                        })
                                        .bg(Hsla::from(with_alpha(t.text, 0.03)))
                                        .flex()
                                        .items_baseline()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(76.0))
                                                .flex_none()
                                                .text_size(px(11.0))
                                                .text_color(Hsla::from(t.muted))
                                                .child(row.label),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(t.scale.px(13.0))
                                                .text_color(Hsla::from(t.text))
                                                .child(SharedString::from(row.value)),
                                        )
                                })),
                        )
                        .children(parsed.warnings.into_iter().map(|w| {
                            div()
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(Hsla::from(with_alpha(t.accent, 0.08)))
                                .text_size(px(12.0))
                                .text_color(Hsla::from(t.muted))
                                .child(SharedString::from(w))
                        }))
                        .children(parsed.errors.into_iter().map(|err| {
                            div()
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(Hsla::from(t.error_wash()))
                                .text_size(px(12.0))
                                .text_color(Hsla::from(t.error))
                                .child(SharedString::from(err))
                        })),
                )
            })
            // Footer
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
                        Button::new("qe-cancel-btn", &t)
                            .label("Cancel")
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("qe-continue-wrap")
                            .debug_selector(|| "quick-event-continue".into())
                            .track_focus(&self.edit_btn_focus)
                            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                                if ev.keystroke.key == "space" {
                                    this.continue_editing(cx);
                                    cx.stop_propagation();
                                } else if ev.keystroke.key == "enter" {
                                    this.create(cx);
                                    cx.stop_propagation();
                                }
                            }))
                            .child(
                                Button::new("qe-continue-btn", &t)
                                    .label("Continue editing [Space]")
                                    .size(ButtonSize::Sm)
                                    .variant(ButtonVariant::Outline)
                                    .disabled(is_empty)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.continue_editing(cx);
                                    })),
                            ),
                    )
                    .child(
                        Button::new("qe-create-btn", &t)
                            .label(format!("{create_label} [Enter]"))
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Primary)
                            .disabled(!parsed.ready)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.create(cx);
                            })),
                    ),
            );

        div()
            .id("quick-event-backdrop")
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
