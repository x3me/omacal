use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, Styled, Window,
};

use crate::backend::settings::TemperatureUnit;
use crate::ui::components::{clamped_popover_origin, Button, ButtonSize, ButtonVariant, WeatherGlyph};
use crate::ui::logic::drag::Size;
use crate::ui::logic::format::{
    format_temp, format_wind, long_month, long_weekday, weather_date_key_in, weather_freshness,
    weather_source_line, zoned_at,
};
use crate::ui::state::{CalendarStore, OverlayLayer, WeatherPopoverState};
use crate::ui::theme_gpui::with_alpha;

pub fn render_weather_popover(
    store: &Entity<CalendarStore>,
    wp: &WeatherPopoverState,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let s = store.read(cx);
    let t = s.tokens.clone();
    let Some(report) = s.weather.as_ref() else {
        return div().into_any_element();
    };
    let tz = s.tz();
    let now_ms = crate::now_ms();
    let day_key = weather_date_key_in(wp.day_start_ms, &tz);
    let today_key = weather_date_key_in(now_ms, &tz);
    let is_today = day_key == today_key;

    let Some(day) = report.days.iter().find(|d| d.date == day_key) else {
        return div().into_any_element();
    };

    let unit = s.temperature_unit;
    let unit_suffix = if unit == TemperatureUnit::Fahrenheit {
        "°F"
    } else {
        "°C"
    };
    let now = if is_today {
        report.current.as_ref()
    } else {
        None
    };

    let z = zoned_at(wp.day_start_ms, &tz);
    let day_label = format!(
        "{}, {} {}",
        long_weekday(z.weekday()),
        z.day(),
        long_month(z.month())
    );
    let as_of = now
        .and_then(|n| n.at.split('T').nth(1))
        .map(|s| s.chars().take(5).collect::<String>());
    let heading = if now.is_some() {
        match as_of {
            Some(ref hm) => format!("Now, as of {hm}"),
            None => "Now".into(),
        }
    } else if is_today {
        "Today".into()
    } else {
        day_label
    };

    let (age_label, stale) = weather_freshness(report.fetched_at, now_ms);
    let age_line = if stale {
        format!("{age_label} · may be out of date")
    } else {
        age_label
    };

    let origin = clamped_popover_origin(
        wp.anchor,
        Size {
            width: 270.0,
            height: 240.0,
        },
        window,
        8.0,
    );

    let s_close = store.clone();
    let s_refresh = store.clone();

    let card = div()
        .id("weather-popover-card")
        .debug_selector(|| "weather-popover-card".into())
        .w(px(270.0))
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
                0.45,
            )),
            offset: gpui::point(px(0.0), px(8.0)),
            blur_radius: px(28.0),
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
                .gap(px(10.0))
                .child(
                    WeatherGlyph::new(
                        now.map(|n| n.bucket.as_str()).unwrap_or(day.bucket.as_str()),
                        t.text,
                    )
                    .size_px(30.0),
                )
                .child(
                    div()
                        .text_size(px(28.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Hsla::from(t.text))
                        .child(SharedString::from(format!(
                            "{}{}",
                            format_temp(now.map(|n| n.temp).unwrap_or(day.tmax), unit),
                            unit_suffix
                        ))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Hsla::from(t.text))
                                .child(SharedString::from(
                                    report
                                        .place
                                        .clone()
                                        .unwrap_or_else(|| "Unknown place".into())
                                        .to_uppercase(),
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(Hsla::from(t.muted))
                                .child(weather_source_line(report.source)),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(Hsla::from(t.muted))
                        .child(SharedString::from(heading)),
                )
                .child(
                    Button::new("weather-refresh-btn", &t)
                        .label("↻")
                        .size(ButtonSize::Xs)
                        .variant(ButtonVariant::Ghost)
                        .on_click(move |_, _, cx| {
                            s_refresh.update(cx, |s, cx| s.refresh_weather(cx));
                        }),
                ),
        )
        .when_some(now, |el, cur| {
            el.child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(stat_col("FEELS", &format!("{}°", format_temp(cur.feels, unit)), &t))
                    .child(stat_col("WIND", &format_wind(cur.wind_kmh, unit), &t))
                    .child(stat_col("HUMID", &format!("{}%", cur.humidity), &t)),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(Hsla::from(t.muted))
                    .child(SharedString::from(format!(
                        "High {}° · Low {}°",
                        format_temp(day.tmax, unit),
                        format_temp(day.tmin, unit)
                    ))),
            )
        })
        .when(now.is_none(), |el| {
            el.child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(stat_col("LOW", &format!("{}°", format_temp(day.tmin, unit)), &t))
                    .when_some(day.rain_chance, |el, rc| {
                        el.child(stat_col("RAIN", &format!("{rc}%"), &t))
                    })
                    .when_some(day.wind_max_kmh, |el, wm| {
                        el.child(stat_col("WIND", &format_wind(wm, unit), &t))
                    }),
            )
        })
        .when(day.sunrise.is_some() && day.sunset.is_some(), |el| {
            el.child(
                div()
                    .text_size(px(11.0))
                    .text_color(Hsla::from(t.muted))
                    .child(SharedString::from(format!(
                        "Sunrise {} · Sunset {}",
                        day.sunrise.as_deref().unwrap_or(""),
                        day.sunset.as_deref().unwrap_or("")
                    ))),
            )
        })
        .child(
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(Hsla::from(t.hairline))
                .text_size(px(10.5))
                .font_weight(if stale {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(Hsla::from(if stale { t.error } else { t.muted }))
                .child(SharedString::from(age_line)),
        );

    div()
        .id("weather-popover-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            s_close.update(cx, |s, cx| {
                s.overlays
                    .retain(|o| !matches!(o, OverlayLayer::WeatherPopover(_)));
                cx.notify();
            });
            cx.stop_propagation();
        })
        .child(
            div()
                .absolute()
                .left(origin.x)
                .top(origin.y)
                .child(card),
        )
        .into_any_element()
}

fn stat_col(
    label: &str,
    val: &str,
    t: &crate::ui::theme_gpui::ThemeTokens,
) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(10.0))
                .text_color(Hsla::from(t.muted))
                .child(SharedString::from(label.to_string())),
        )
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(Hsla::from(t.text))
                .child(SharedString::from(val.to_string())),
        )
}
