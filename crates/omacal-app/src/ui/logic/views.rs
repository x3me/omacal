use serde::{Deserialize, Serialize};

use crate::backend::settings::DefaultView;

/// The five calendar views in switcher order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Day,
    Week,
    Month,
    Year,
    #[serde(rename = "bigyear")]
    BigYear,
}

impl View {
    pub const ALL: [Self; 5] = [
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Year,
        Self::BigYear,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Year => "year",
            Self::BigYear => "bigyear",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Day => "Day",
            Self::Week => "Week",
            Self::Month => "Month",
            Self::Year => "Year",
            Self::BigYear => "Big Year",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "day" => Some(Self::Day),
            "week" => Some(Self::Week),
            "month" => Some(Self::Month),
            "year" => Some(Self::Year),
            "bigyear" => Some(Self::BigYear),
            _ => None,
        }
    }

    pub const fn is_listable(self) -> bool {
        matches!(self, Self::Day | Self::Week | Self::Month)
    }

    pub const fn from_default_view(d: DefaultView) -> Self {
        match d {
            DefaultView::Day => Self::Day,
            DefaultView::Week => Self::Week,
            DefaultView::Month => Self::Month,
            DefaultView::Year => Self::Year,
            DefaultView::BigYear => Self::BigYear,
        }
    }

    pub const fn into_default_view(self) -> DefaultView {
        match self {
            Self::Day => DefaultView::Day,
            Self::Week => DefaultView::Week,
            Self::Month => DefaultView::Month,
            Self::Year => DefaultView::Year,
            Self::BigYear => DefaultView::BigYear,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultViewChoice {
    Fixed(View),
    Last,
}

pub const DEFAULT_VIEW_OPTIONS: [(DefaultViewChoice, &str); 6] = [
    (DefaultViewChoice::Fixed(View::Day), "Day"),
    (DefaultViewChoice::Fixed(View::Week), "Week"),
    (DefaultViewChoice::Fixed(View::Month), "Month"),
    (DefaultViewChoice::Fixed(View::Year), "Year"),
    (DefaultViewChoice::Fixed(View::BigYear), "Big Year"),
    (DefaultViewChoice::Last, "Last view"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_round_trip_and_listable() {
        for v in View::ALL {
            assert_eq!(View::parse(v.as_str()), Some(v));
            assert_eq!(View::from_default_view(v.into_default_view()), v);
        }
        assert!(View::Day.is_listable());
        assert!(View::Week.is_listable());
        assert!(View::Month.is_listable());
        assert!(!View::Year.is_listable());
        assert!(!View::BigYear.is_listable());
        assert_eq!(View::parse("unknown"), None);
    }
}
