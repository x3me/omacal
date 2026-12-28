pub mod login_prompt;
pub mod toast;

pub use login_prompt::render_login_prompt;
pub use toast::{render_toasts, schedule_toast_timers, ToastUiState};

use gpui::prelude::FluentBuilder;
use gpui::{
    deferred, div, px, App, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use crate::ui::logic::format::{active_group_index, apply_group_refusal, group_chord_label, live_ids};
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

/// Renders non-header overlays (dialogs, modals, switchers) in rank order.
/// M5 and M6 will replace these clean extension slots with the full rich modals.
pub fn render_active_overlays(
    store: &Entity<CalendarStore>,
    _window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let snap = store.read(cx);
    let overlays = snap.overlays.clone();
    let t = snap.tokens.clone();

    let mut non_menu: Vec<(usize, OverlayLayer)> = overlays
        .into_iter()
        .enumerate()
        .filter(|(_, o)| !matches!(o, OverlayLayer::HamburgerMenu))
        .collect();
    non_menu.sort_by_key(|(_, o)| o.escape_rank());

    if non_menu.is_empty() {
        return div().into_any_element();
    }

    let layers = non_menu.into_iter().map(|(idx, layer)| {
        let s_close = store.clone();
        let rank = layer.escape_rank() as usize;

        let (title, body): (String, gpui::AnyElement) = match &layer {
            OverlayLayer::CalendarGroupSwitcher => {
                let groups = snap.calendar_groups.clone();
                let cals = snap.calendars.clone();
                let active = active_group_index(&groups, &cals);
                let s_apply = store.clone();
                let content = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .min_w(px(280.0))
                    .when(groups.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(12.0))
                                .text_color(Hsla::from(t.muted))
                                .child("No saved calendar groups yet."),
                        )
                    })
                    .children(groups.into_iter().enumerate().map(|(gi, grp)| {
                        let is_active = active == Some(gi);
                        let hint = group_chord_label(gi);
                        let s_g = s_apply.clone();
                        let g_clone = grp.clone();
                        let c_clone = cals.clone();
                        div()
                            .id(("group-row", gi))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .when(is_active, |el| el.bg(Hsla::from(with_alpha(t.accent, 0.16))))
                            .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))))
                            .on_click(move |_, _window, cx| {
                                s_g.update(cx, |s, cx| {
                                    if let Some(msg) = apply_group_refusal(&g_clone, &c_clone) {
                                        s.error = Some(msg.into());
                                    } else {
                                        let ids = live_ids(&g_clone, &c_clone);
                                        s.set_calendars_shown(ids, cx);
                                        s.overlays.retain(|o| {
                                            !matches!(o, OverlayLayer::CalendarGroupSwitcher)
                                        });
                                    }
                                    cx.notify();
                                });
                            })
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(Hsla::from(t.text))
                                    .child(grp.name),
                            )
                            .when_some(hint, |el, h| {
                                el.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child(h),
                                )
                            })
                    }))
                    .into_any_element();
                ("Calendar groups".into(), content)
            }
            OverlayLayer::InviteTray => {
                let count = snap.invites.len() + snap.declines.len() + snap.changes.len();
                (
                    format!("Invitations & updates ({count})"),
                    div()
                        .text_size(px(12.5))
                        .text_color(Hsla::from(t.muted))
                        .child(format!(
                            "{} unanswered · {} declined · {} changed",
                            snap.invites.len(),
                            snap.declines.len(),
                            snap.changes.len()
                        ))
                        .into_any_element(),
                )
            }
            OverlayLayer::CalendarPopover => (
                "Calendars".into(),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .min_w(px(260.0))
                    .children(snap.calendars.iter().enumerate().map(|(ci, c)| {
                        div()
                            .id(("cal-pop-row", ci))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .px(px(6.0))
                            .py(px(4.0))
                            .text_size(px(12.0))
                            .text_color(Hsla::from(t.text))
                            .child(SharedString::from(c.summary.clone()))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(Hsla::from(t.muted))
                                    .child(if c.selected { "Shown" } else { "Hidden" }),
                            )
                    }))
                    .into_any_element(),
            ),
            OverlayLayer::SearchOverlay => (
                "Search".into(),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Search overlay slot (M5).")
                    .into_any_element(),
            ),
            OverlayLayer::CommandPalette => (
                "Command palette".into(),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Command palette slot (M5).")
                    .into_any_element(),
            ),
            OverlayLayer::QuickEventModal { .. } => (
                "Quick add".into(),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Quick add modal slot (M5).")
                    .into_any_element(),
            ),
            OverlayLayer::SettingsModal(tab) => (
                format!("Settings — {tab:?}"),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Settings modal slot (M6).")
                    .into_any_element(),
            ),
            OverlayLayer::ShortcutSheet => (
                "Keyboard shortcuts".into(),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Shortcut sheet slot (M5).")
                    .into_any_element(),
            ),
            OverlayLayer::EventForm(_) => (
                "Event".into(),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Event form slot (M5).")
                    .into_any_element(),
            ),
            OverlayLayer::EventPopover(pop) => (
                pop.detail
                    .title
                    .clone()
                    .unwrap_or_else(|| "Event details".into()),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Event popover slot (M5).")
                    .into_any_element(),
            ),
            OverlayLayer::ImportPanel { path } => (
                "Import .ics".into(),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child(SharedString::from(format!("File: {path}")))
                    .into_any_element(),
            ),
            OverlayLayer::ProposalPanel(_) => (
                "Proposed time".into(),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Proposal panel slot (M5).")
                    .into_any_element(),
            ),
            OverlayLayer::SaveConfirm(_)
            | OverlayLayer::DeleteConfirm(_)
            | OverlayLayer::MoveConfirm(_) => (
                "Confirm".into(),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Confirmation dialog slot (M5).")
                    .into_any_element(),
            ),
            OverlayLayer::WeatherPopover(_) => (
                "Forecast".into(),
                div()
                    .text_size(px(12.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Weather popover slot (M5).")
                    .into_any_element(),
            ),
            OverlayLayer::HamburgerMenu => unreachable!(),
        };

        let s_btn = s_close.clone();
        let modal = div()
            .id(("overlay-dialog", idx))
            .min_w(px(320.0))
            .max_w(px(520.0))
            .p(px(16.0))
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
                    0.45,
                )),
                offset: gpui::point(px(0.0), px(12.0)),
                blur_radius: px(32.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .flex()
            .flex_col()
            .gap(px(10.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(t.scale.px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Hsla::from(t.text))
                            .child(SharedString::from(title)),
                    )
                    .child(
                        Button::new(("overlay-close", idx), &t)
                            .label("×")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, _window, cx| {
                                s_btn.update(cx, |s, cx| {
                                    s.pop_top_overlay();
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(body);

        let backdrop = div()
            .id(("overlay-backdrop", idx))
            .absolute()
            .inset_0()
            .bg(Hsla::from(with_alpha(
                gpui::Rgba {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
                0.28,
            )))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                s_close.update(cx, |s, cx| {
                    s.pop_top_overlay();
                    cx.notify();
                });
            })
            .child(modal);

        deferred(backdrop).with_priority(rank + 2)
    });

    div().children(layers).into_any_element()
}
