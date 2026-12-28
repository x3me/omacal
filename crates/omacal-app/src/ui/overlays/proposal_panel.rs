use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, Styled, Window,
};

use crate::backend::proposal::Proposal;
use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use crate::ui::logic::eventform::{Scope, SendUpdates};
use crate::ui::logic::format::{format_clock_in, format_date_with_weekday, zoned_at};
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

pub(crate) fn render_proposal_panel(
    store: &Entity<CalendarStore>,
    proposal: &Proposal,
    _window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let s = store.read(cx);
    let t = s.tokens.clone();
    let tz = s.tz();
    let date_fmt = s.date_format;
    let time_fmt = s.time_format;
    let now_ms = crate::now_ms();

    let who = proposal
        .from_name
        .as_deref()
        .or(proposal.from_email.as_deref())
        .unwrap_or("A guest");
    let title = proposal.title.as_deref().unwrap_or("(no title)");
    let done = proposal.start_ms == proposal.proposed_start_ms
        && proposal.end_ms == proposal.proposed_end_ms;
    let passed = proposal.proposed_start_ms < now_ms;

    let span_str = |start: i64, end: i64| -> String {
        let d_start = zoned_at(start, &tz).date();
        let d_end = zoned_at(end, &tz).date();
        let s_at = format!(
            "{} · {}",
            format_date_with_weekday(start, date_fmt, &tz),
            format_clock_in(start, time_fmt, &tz)
        );
        if d_start == d_end {
            format!("{s_at} – {}", format_clock_in(end, time_fmt, &tz))
        } else {
            let e_at = format!(
                "{} · {}",
                format_date_with_weekday(end, date_fmt, &tz),
                format_clock_in(end, time_fmt, &tz)
            );
            format!("{s_at} – {e_at}")
        }
    };

    let s_close = store.clone();
    let s_keep = store.clone();
    let s_done_close = store.clone();
    let s_move = store.clone();
    let prop_move = proposal.clone();

    let dialog = div()
        .id("proposal-panel-dialog")
        .debug_selector(|| "proposal-panel-dialog".into())
        .w(px(460.0))
        .max_h(px(600.0))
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
                        .child(SharedString::from(format!("{who} proposes a new time"))),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(Hsla::from(t.muted))
                        .child(SharedString::from(title.to_string())),
                ),
        )
        .child(
            div()
                .px(px(18.0))
                .pb(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(Hsla::from(t.hairline))
                        .bg(Hsla::from(with_alpha(t.text, 0.03)))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px(px(10.0))
                                .py(px(8.0))
                                .flex()
                                .items_baseline()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(64.0))
                                        .flex_none()
                                        .text_size(px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child("Now"),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(12.5))
                                        .text_color(Hsla::from(t.muted))
                                        .child(SharedString::from(span_str(
                                            proposal.start_ms,
                                            proposal.end_ms,
                                        ))),
                                ),
                        )
                        .child(
                            div()
                                .border_t_1()
                                .border_color(Hsla::from(t.hairline))
                                .px(px(10.0))
                                .py(px(8.0))
                                .flex()
                                .items_baseline()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .w(px(64.0))
                                        .flex_none()
                                        .text_size(px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child("Proposed"),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.text))
                                        .child(SharedString::from(span_str(
                                            proposal.proposed_start_ms,
                                            proposal.proposed_end_ms,
                                        ))),
                                ),
                        ),
                )
                .when(!proposal.from_is_guest, |el| {
                    let sender = proposal
                        .from_email
                        .as_deref()
                        .unwrap_or("Whoever sent this");
                    el.child(
                        div()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(Hsla::from(t.error_wash()))
                            .text_size(px(12.0))
                            .text_color(Hsla::from(t.error))
                            .child(SharedString::from(format!(
                                "{sender} is not on this meeting’s guest list."
                            ))),
                    )
                })
                .when(done, |el| {
                    el.child(
                        div()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(Hsla::from(with_alpha(t.text, 0.06)))
                            .text_size(px(12.0))
                            .text_color(Hsla::from(t.text))
                            .child("The meeting is already at this time."),
                    )
                })
                .when(!done, |el| {
                    el.when(passed, |el| {
                        el.child(
                            div()
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(Hsla::from(t.error_wash()))
                                .text_size(px(12.0))
                                .text_color(Hsla::from(t.error))
                                .child("The proposed time has already passed."),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(Hsla::from(t.muted))
                            .child(if proposal.repeats {
                                "Only this date moves. The other dates stay as they are. Keeping the current time sends nothing to anybody."
                            } else {
                                "Keeping the current time sends nothing to anybody."
                            }),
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
                .when(done, |el| {
                    el.child(div().flex_1()).child(
                        Button::new("proposal-done-close", &t)
                            .label("Close")
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Primary)
                            .on_click(move |_, _, cx| {
                                s_done_close.update(cx, |s, cx| {
                                    s.overlays
                                        .retain(|o| !matches!(o, OverlayLayer::ProposalPanel(_)));
                                    cx.notify();
                                });
                            }),
                    )
                })
                .when(!done, |el| {
                    el.child(
                        Button::new("proposal-keep-btn", &t)
                            .label("Keep current time")
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Ghost)
                            .on_click(move |_, _, cx| {
                                s_keep.update(cx, |s, cx| {
                                    s.overlays
                                        .retain(|o| !matches!(o, OverlayLayer::ProposalPanel(_)));
                                    cx.notify();
                                });
                            }),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("proposal-move-btn", &t)
                            .label(if proposal.mails_guests {
                                "Move and notify guests"
                            } else {
                                "Move meeting"
                            })
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Primary)
                            .on_click(move |_, _, cx| {
                                let p = prop_move.clone();
                                let store_ref = s_move.clone();
                                let backend = store_ref.read(cx).backend.clone();
                                store_ref.update(cx, |s, cx| {
                                    s.overlays
                                        .retain(|o| !matches!(o, OverlayLayer::ProposalPanel(_)));
                                    cx.notify();
                                });
                                if let Some(b) = backend {
                                    cx.spawn(async move |cx| {
                                        let ev_id = p.event_id;
                                        let res = b
                                            .run(move |state| async move {
                                                crate::backend::events::event_detail(&state, ev_id)
                                                    .await
                                            })
                                            .await;
                                        store_ref.update(cx, |s, cx| match res {
                                            Ok(detail) => {
                                                s.commit_move_event(
                                                    &detail,
                                                    p.start_ms,
                                                    p.end_ms,
                                                    p.proposed_start_ms,
                                                    p.proposed_end_ms,
                                                    Scope::This,
                                                    if p.mails_guests {
                                                        SendUpdates::All
                                                    } else {
                                                        SendUpdates::None
                                                    },
                                                    cx,
                                                );
                                            }
                                            Err(e) => {
                                                s.error = Some(e);
                                                cx.notify();
                                            }
                                        });
                                    })
                                    .detach();
                                }
                            }),
                    )
                }),
        );

    div()
        .id("proposal-panel-backdrop")
        .absolute()
        .inset_0()
        .bg(Hsla::from(with_alpha(t.bg, 0.48)))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            s_close.update(cx, |s, cx| {
                s.overlays
                    .retain(|o| !matches!(o, OverlayLayer::ProposalPanel(_)));
                cx.notify();
            });
            cx.stop_propagation();
        })
        .child(dialog)
        .into_any_element()
}
