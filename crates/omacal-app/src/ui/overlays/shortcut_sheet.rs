use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use crate::ui::logic::keyboardnav::{
    chords, edit_chords, grouped_shortcuts, ShortcutGroup, EVENT_SHORTCUTS,
};
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

pub fn render_shortcut_sheet(
    store: &Entity<CalendarStore>,
    _window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let t = store.read(cx).tokens.clone();
    let groups = grouped_shortcuts();
    let chord_rows = chords();
    let edit_chord_rows = edit_chords();
    let s_close = store.clone();
    let s_btn = store.clone();

    let kbd_badge = |label: String| {
        div()
            .min_w(px(28.0))
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .bg(Hsla::from(t.bg))
            .border_1()
            .border_color(Hsla::from(t.hairline))
            .text_center()
            .text_size(px(11.5))
            .text_color(Hsla::from(t.text))
            .child(SharedString::from(label))
    };

    let row_item = |label: String, what: &'static str, hint: Option<&'static str>| {
        div()
            .flex()
            .items_start()
            .gap(px(14.0))
            .child(div().w(px(112.0)).flex_none().child(kbd_badge(label)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(t.scale.px(12.5))
                            .text_color(Hsla::from(t.text))
                            .child(what),
                    )
                    .when_some(hint, |el, h| {
                        el.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(Hsla::from(t.muted))
                                .child(h),
                        )
                    }),
            )
    };

    let sheet = div()
        .id("shortcut-sheet-dialog")
        .debug_selector(|| "shortcut-sheet-dialog".into())
        .w(px(560.0))
        .max_h(px(640.0))
        .overflow_y_scroll()
        .p(px(20.0))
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
        .flex()
        .flex_col()
        .gap(px(8.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb(px(4.0))
                .child(
                    div()
                        .text_size(t.scale.px(14.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Hsla::from(t.text))
                        .child("Keyboard shortcuts"),
                )
                .child(
                    Button::new("shortcut-sheet-close", &t)
                        .label("×")
                        .size(ButtonSize::Xs)
                        .variant(ButtonVariant::Ghost)
                        .on_click(move |_, _, cx| {
                            s_btn.update(cx, |s, cx| {
                                s.overlays
                                    .retain(|o| !matches!(o, OverlayLayer::ShortcutSheet));
                                cx.notify();
                            });
                        }),
                ),
        )
        .children(groups.into_iter().map(|(group, items)| {
            let is_doing = group == ShortcutGroup::DoingThings;
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .mt(px(6.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Hsla::from(t.muted))
                        .child(SharedString::from(group.label().to_uppercase())),
                )
                .children(
                    items
                        .into_iter()
                        .map(|s| row_item(s.label.to_string(), s.text, s.hint)),
                )
                .when(is_doing, |el| {
                    el.children(
                        chord_rows
                            .iter()
                            .map(|c| row_item(c.label.clone(), c.text, c.hint)),
                    )
                })
        }))
        .child(
            div()
                .mt(px(8.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Hsla::from(t.muted))
                .child("EVENT DETAILS"),
        )
        .children(
            EVENT_SHORTCUTS
                .iter()
                .map(|s| row_item(s.label.to_string(), s.text, None)),
        )
        .child(
            div()
                .mt(px(8.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Hsla::from(t.muted))
                .child("EDITING AN EVENT"),
        )
        .children(
            edit_chord_rows
                .iter()
                .map(|c| row_item(c.label.clone(), c.text, c.hint)),
        )
        .child(
            div()
                .mt(px(8.0))
                .text_size(px(11.5))
                .text_color(Hsla::from(t.muted))
                .child("Escape closes this."),
        );

    div()
        .id("shortcut-sheet-backdrop")
        .absolute()
        .inset_0()
        .bg(Hsla::from(with_alpha(
            gpui::Rgba {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            0.35,
        )))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            s_close.update(cx, |s, cx| {
                s.overlays
                    .retain(|o| !matches!(o, OverlayLayer::ShortcutSheet));
                cx.notify();
            });
            cx.stop_propagation();
        })
        .child(sheet)
        .into_any_element()
}
