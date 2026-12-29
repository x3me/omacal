use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::ui::components::TextInput;
use crate::ui::logic::palette::{
    build_add_calendar_rows, build_calendar_rows, build_palette_rows, can_add_calendar,
    filter_palette_rows, PaletteAction, PaletteContext, PaletteRow,
};
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

pub type PaletteDispatchFn = Rc<dyn Fn(PaletteAction, &mut Window, &mut App)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaletteListing {
    Commands,
    Calendars,
}

pub struct CommandPaletteView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    input: Entity<TextInput>,
    query: String,
    active: usize,
    listing: PaletteListing,
    on_dispatch: PaletteDispatchFn,
    _sub: Subscription,
}

impl CommandPaletteView {
    pub fn new(
        store: Entity<CalendarStore>,
        on_dispatch: PaletteDispatchFn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = store.read(cx).tokens.clone();
        let weak_chg = cx.weak_entity();
        let input = cx.new(|cx| {
            TextInput::new("", "Type a command…", &t, cx).on_change(move |txt, _, cx| {
                let q = txt.to_string();
                let _ = weak_chg.update(cx, |this, cx| {
                    this.query = q;
                    this.active = 0;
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
            active: 0,
            listing: PaletteListing::Commands,
            on_dispatch,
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
                .retain(|o| !matches!(o, OverlayLayer::CommandPalette));
            cx.notify();
        });
    }

    fn matches(&self, cx: &App) -> Vec<PaletteRow> {
        let s = self.store.read(cx);
        match self.listing {
            PaletteListing::Commands => {
                let rows = build_palette_rows(&PaletteContext {
                    view: s.view,
                    event_selected: s.keyboard_active && s.keyboard_cursor.event_id.is_some(),
                    calendar_groups: &s.calendar_groups,
                    calendars: &s.calendars,
                });
                filter_palette_rows(&rows, &self.query)
            }
            PaletteListing::Calendars => {
                let cal_rows = build_calendar_rows(&s.calendars);
                let mut out = filter_palette_rows(&cal_rows, &self.query);
                out.extend(build_add_calendar_rows(&s.calendars, &self.query));
                out
            }
        }
    }

    fn run_row(&mut self, row: PaletteRow, window: &mut Window, cx: &mut Context<Self>) {
        if row.action == PaletteAction::Calendars {
            self.listing = PaletteListing::Calendars;
            self.query.clear();
            self.active = 0;
            self.input.update(cx, |inp, cx| {
                inp.set_value("", cx);
                inp.focus(window, cx);
            });
            cx.notify();
            return;
        }

        self.close(cx);
        match row.action {
            PaletteAction::Calendar(cal_id) => {
                self.store.update(cx, |s, cx| {
                    if let Some(cal) = s.calendars.iter().find(|c| c.id == cal_id) {
                        let next = !cal.selected;
                        s.set_calendar_selected(cal_id, next, cx);
                    }
                });
            }
            PaletteAction::AddCalendar {
                account_id,
                address,
            } => {
                self.store.update(cx, |s, cx| {
                    s.add_google_calendar(account_id, address, cx);
                });
            }
            other => {
                let cb = self.on_dispatch.clone();
                cb(other, window, cx);
            }
        }
    }
}

impl Focusable for CommandPaletteView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CommandPaletteView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, calendars) = {
            let s = self.store.read(cx);
            (s.tokens.clone(), s.calendars.clone())
        };
        let matches = self.matches(cx);
        let active_idx = if matches.is_empty() {
            None
        } else {
            Some(self.active.min(matches.len() - 1))
        };

        let empty_label = match self.listing {
            PaletteListing::Commands => "No commands",
            PaletteListing::Calendars => "No calendars",
        };
        let hint_line = (self.listing == PaletteListing::Calendars && can_add_calendar(&calendars))
            .then_some("Type a calendar, or user@domain to add a Google calendar");

        let matches_for_key = matches.clone();

        let panel = div()
            .id("command-palette-dialog")
            .debug_selector(|| "command-palette-dialog".into())
            .track_focus(&self.focus_handle)
            .w(px(460.0))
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
                let len = matches_for_key.len();
                match ev.keystroke.key.as_str() {
                    "down" if len > 0 => {
                        let cur = this.active.min(len - 1);
                        this.active = (cur + 1).min(len - 1);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "up" if len > 0 => {
                        let cur = this.active.min(len - 1);
                        this.active = cur.saturating_sub(1);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "enter" if len > 0 => {
                        let cur = this.active.min(len - 1);
                        if let Some(r) = matches_for_key.get(cur).cloned() {
                            this.run_row(r, window, cx);
                        }
                        cx.stop_propagation();
                    }
                    "backspace"
                        if this.query.is_empty() && this.listing == PaletteListing::Calendars =>
                    {
                        this.listing = PaletteListing::Commands;
                        this.active = 0;
                        cx.notify();
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("command-palette-input")
                    .debug_selector(|| "command-palette-input".into())
                    .p(px(10.0))
                    .border_b_1()
                    .border_color(Hsla::from(t.hairline))
                    .child(self.input.clone()),
            )
            .when_some(hint_line, |el, hint| {
                el.child(
                    div()
                        .px(px(12.0))
                        .py(px(4.0))
                        .text_size(px(10.5))
                        .text_color(Hsla::from(t.muted))
                        .child(hint),
                )
            })
            .when(matches.is_empty(), |el| {
                el.child(
                    div()
                        .px(px(14.0))
                        .py(px(10.0))
                        .text_size(px(11.5))
                        .text_color(Hsla::from(t.muted))
                        .child(empty_label),
                )
            })
            .when(!matches.is_empty(), |el| {
                el.child(
                    div()
                        .id("command-palette-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(4.0))
                        .flex()
                        .flex_col()
                        .children(matches.into_iter().enumerate().map(|(i, row)| {
                            let is_act = active_idx == Some(i);
                            let row_run = row.clone();
                            div()
                                .id(("palette-opt", i))
                                .debug_selector(move || format!("palette-opt-{i}"))
                                .w_full()
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .when(is_act, |el| {
                                    el.bg(Hsla::from(with_alpha(t.text, 0.08)))
                                })
                                .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.07))))
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.run_row(row_run.clone(), window, cx);
                                }))
                                .child(
                                    div()
                                        .w(px(102.0))
                                        .flex_none()
                                        .text_size(px(9.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(if is_act {
                                            t.accent
                                        } else {
                                            t.muted
                                        }))
                                        .child(SharedString::from(
                                            row.group.label().to_uppercase(),
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(t.scale.px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(Hsla::from(t.text))
                                        .child(SharedString::from(row.text)),
                                )
                                .when_some(row.label, |el, lbl| {
                                    el.child(
                                        div()
                                            .flex_none()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(Hsla::from(t.hairline))
                                            .bg(Hsla::from(t.bg))
                                            .text_size(px(11.0))
                                            .text_color(Hsla::from(if is_act {
                                                t.text
                                            } else {
                                                t.muted
                                            }))
                                            .child(SharedString::from(lbl)),
                                    )
                                })
                        })),
                )
            });

        div()
            .id("command-palette-backdrop")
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
