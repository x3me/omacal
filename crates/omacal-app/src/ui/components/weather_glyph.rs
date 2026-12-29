use gpui::{div, px, App, Hsla, IntoElement, ParentElement, RenderOnce, Rgba, Styled, Window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherBucket {
    Clear,
    Partly,
    Overcast,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunder,
}

impl WeatherBucket {
    pub fn parse(bucket: &str) -> Self {
        match bucket {
            "clear" => Self::Clear,
            "partly" => Self::Partly,
            "overcast" => Self::Overcast,
            "fog" => Self::Fog,
            "drizzle" => Self::Drizzle,
            "rain" => Self::Rain,
            "snow" => Self::Snow,
            "thunder" => Self::Thunder,
            _ => Self::Overcast,
        }
    }

    pub const fn glyph(self) -> &'static str {
        match self {
            Self::Clear => "☀",
            Self::Partly => "⛅",
            Self::Overcast => "☁",
            Self::Fog => "≡",
            Self::Drizzle => "🌦",
            Self::Rain => "🌧",
            Self::Snow => "❄",
            Self::Thunder => "⚡",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Partly => "Partly cloudy",
            Self::Overcast => "Overcast",
            Self::Fog => "Fog",
            Self::Drizzle => "Drizzle",
            Self::Rain => "Rain",
            Self::Snow => "Snow",
            Self::Thunder => "Thunderstorm",
        }
    }
}

#[derive(IntoElement)]
pub struct WeatherGlyph {
    bucket: WeatherBucket,
    color: Rgba,
    size_px: f32,
}

impl WeatherGlyph {
    pub fn new(bucket: &str, color: Rgba) -> Self {
        Self {
            bucket: WeatherBucket::parse(bucket),
            color,
            size_px: 12.0,
        }
    }

    pub fn size_px(mut self, size_px: f32) -> Self {
        self.size_px = size_px;
        self
    }
}

impl RenderOnce for WeatherGlyph {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(self.size_px))
            .line_height(px(self.size_px * 1.15))
            .text_color(Hsla::from(self.color))
            .child(self.bucket.glyph())
    }
}
