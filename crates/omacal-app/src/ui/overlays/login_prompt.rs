use gpui::prelude::FluentBuilder;
use gpui::{
    deferred, div, px, App, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, Styled, Window,
};

use crate::backend::settings::{Setting, StartOnLogin};
use crate::ui::components::{Button, ButtonVariant};
use crate::ui::state::CalendarStore;
use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

pub fn render_login_prompt(
    store: &Entity<CalendarStore>,
    tokens: &ThemeTokens,
    _window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let snap = store.read(cx);
    if !snap.login_prompt_visible {
        return div().into_any_element();
    }
    let desktop = snap
        .settings
        .as_ref()
        .map(|s| s.desktop.as_str())
        .unwrap_or(if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        });

    let why = match desktop {
        "omarchy" => "Reminders and the bar widget only work while it runs.",
        "macos" => "Reminders and the menu bar only work while it runs.",
        _ => "Reminders only reach you while it runs.",
    };
    let is_omarchy = desktop == "omarchy";
    let t = tokens.clone();

    let s_bg = store.clone();
    let s_open = store.clone();
    let s_off = store.clone();

    let card = div()
        .id("login-prompt-card")
        .absolute()
        .right(px(16.0))
        .bottom(px(16.0))
        .w(px(340.0))
        .p(px(14.0))
        .rounded(px(8.0))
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
                0.36,
            )),
            offset: gpui::point(px(0.0), px(4.0)),
            blur_radius: px(16.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .flex()
        .flex_col()
        .gap(px(6.0))
        .occlude()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .text_size(t.scale.px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Hsla::from(t.text))
                .child("Start OmaCal when you log in?"),
        )
        .child(
            div()
                .text_size(t.scale.px(12.0))
                .text_color(Hsla::from(t.muted))
                .child(why),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .mt(px(4.0))
                .child(
                    Button::new("login-prompt-bg", &t)
                        .label("In the background")
                        .variant(ButtonVariant::Primary)
                        .on_click(move |_, _window, cx| {
                            s_bg.update(cx, |s, cx| {
                                s.login_prompt_visible = false;
                                s.set_setting(
                                    Setting::StartOnLogin(StartOnLogin::Background),
                                    cx,
                                );
                            });
                        }),
                )
                .child(
                    Button::new("login-prompt-open", &t)
                        .label("With its window")
                        .variant(ButtonVariant::Secondary)
                        .on_click(move |_, _window, cx| {
                            s_open.update(cx, |s, cx| {
                                s.login_prompt_visible = false;
                                s.set_setting(Setting::StartOnLogin(StartOnLogin::Open), cx);
                            });
                        }),
                )
                .child(
                    Button::new("login-prompt-off", &t)
                        .label("Don't start it")
                        .variant(ButtonVariant::Secondary)
                        .on_click(move |_, _window, cx| {
                            s_off.update(cx, |s, cx| {
                                s.login_prompt_visible = false;
                                s.set_setting(Setting::StartOnLogin(StartOnLogin::Off), cx);
                            });
                        }),
                ),
        )
        .when(is_omarchy, |el| {
            el.child(
                div()
                    .mt(px(2.0))
                    .text_size(px(11.0))
                    .text_color(Hsla::from(t.muted))
                    .child("With its window, Omarchy tiles it like any other."),
            )
        })
        .when_some(snap.error.clone(), |el, err| {
            el.child(
                div()
                    .mt(px(2.0))
                    .text_size(px(11.5))
                    .text_color(Hsla::from(t.error))
                    .child(SharedString::from(err)),
            )
        });

    deferred(card).with_priority(5).into_any_element()
}
