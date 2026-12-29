use omacal_core::Placed;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    pub start_ms: i64,
    pub end_ms: i64,
}

const MIN_HEIGHT: f32 = 0.004;

/// Overlapping spans side by side, as fractions of `[day_start_ms, day_end_ms)`.
/// Matches `omacal_core::lay_out_day` / `ui/src/lib/daylayout.ts` identically.
pub fn lay_out_day(spans: &[Interval], day_start_ms: i64, day_end_ms: i64) -> Vec<Placed> {
    if spans.is_empty() {
        return Vec::new();
    }

    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by(|&a, &b| {
        spans[a]
            .start_ms
            .cmp(&spans[b].start_ms)
            .then_with(|| (spans[b].end_ms - spans[b].start_ms).cmp(&(spans[a].end_ms - spans[a].start_ms)))
            .then_with(|| a.cmp(&b))
    });

    let mut column_of = vec![0usize; spans.len()];
    let mut columns_of = vec![1usize; spans.len()];
    let mut active: Vec<i64> = Vec::new();
    let mut cluster: Vec<usize> = Vec::new();
    let mut cluster_end = i64::MIN;

    for i in order {
        let span = spans[i];
        if !cluster.is_empty() && span.start_ms >= cluster_end {
            let cols = active.len();
            for c in cluster.drain(..) {
                columns_of[c] = cols;
            }
            active.clear();
            cluster_end = i64::MIN;
        }
        let col = if let Some(idx) = active.iter().position(|&end| end <= span.start_ms) {
            active[idx] = span.end_ms;
            idx
        } else {
            active.push(span.end_ms);
            active.len() - 1
        };
        column_of[i] = col;
        cluster.push(i);
        cluster_end = cluster_end.max(span.end_ms);
    }
    let cols = active.len();
    for c in cluster {
        columns_of[c] = cols;
    }

    let window = (day_end_ms - day_start_ms).max(1) as f64;
    spans
        .iter()
        .enumerate()
        .map(|(idx, span)| {
            let start = span.start_ms.clamp(day_start_ms, day_end_ms);
            let end = span.end_ms.clamp(start, day_end_ms);
            let top = ((start - day_start_ms) as f64 / window) as f32;
            let height = (((end - start) as f64 / window) as f32).max(MIN_HEIGHT);
            Placed {
                idx,
                column: column_of[idx] as u8,
                columns: columns_of[idx] as u8,
                top,
                height,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// zoom.rs & pinch.rs & visiblehours
// ---------------------------------------------------------------------------

pub const HOUR_PX_DEFAULT: f64 = 70.0;
pub const HOUR_PX_MIN: f64 = 48.0;
pub const HOUR_PX_MAX: f64 = 160.0;
pub const ZOOM_STEP: f64 = 1.25;

pub fn clamp_hour_px(px: f64) -> f64 {
    if !px.is_finite() {
        return HOUR_PX_DEFAULT;
    }
    px.clamp(HOUR_PX_MIN, HOUR_PX_MAX)
}

pub fn hour_px_after_wheel(px: f64, delta_y: f64) -> f64 {
    clamp_hour_px(px * (-delta_y * 0.0025).exp())
}

pub fn hour_px_after_pinch(start_px: f64, scale: f64) -> f64 {
    clamp_hour_px(start_px * scale)
}

pub fn hour_px_stepped(px: f64, dir: i8) -> f64 {
    clamp_hour_px(if dir > 0 { px * ZOOM_STEP } else { px / ZOOM_STEP })
}

pub fn hour_px_fitting(pane_height: f64, hours: f64) -> f64 {
    if hours <= 0.0 || !pane_height.is_finite() {
        return HOUR_PX_DEFAULT;
    }
    clamp_hour_px((pane_height / hours).floor())
}

pub fn scroll_top_keeping(scroll_top: f64, anchor_y: f64, from_px: f64, to_px: f64) -> f64 {
    if from_px <= 0.0 {
        return 0.0;
    }
    ((scroll_top + anchor_y) * (to_px / from_px) - anchor_y).max(0.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinchPhase {
    Begin,
    Update,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pinch {
    pub phase: PinchPhase,
    pub scale: f64,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleHours {
    pub start: u8,
    pub end: u8,
    pub fit: bool,
}

impl Default for VisibleHours {
    fn default() -> Self {
        Self {
            start: 0,
            end: 24,
            fit: false,
        }
    }
}

impl VisibleHours {
    pub fn span_hours(self) -> u8 {
        self.end.saturating_sub(self.start).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agrees_with_omacal_core_lay_out_day() {
        let day_start = 1_700_000_000_000i64;
        let hour = 3_600_000i64;
        let day_end = day_start + 24 * hour;
        let spans = [
            Interval { start_ms: day_start + 9 * hour, end_ms: day_start + 11 * hour },
            Interval { start_ms: day_start + 9 * hour, end_ms: day_start + 10 * hour },
            Interval { start_ms: day_start + 10 * hour, end_ms: day_start + 12 * hour },
            Interval { start_ms: day_start + 13 * hour, end_ms: day_start + 13 * hour },
        ];
        let core_in: Vec<omacal_core::Interval> = spans
            .iter()
            .map(|s| omacal_core::Interval {
                start_ms: s.start_ms,
                end_ms: s.end_ms,
            })
            .collect();
        let expected = omacal_core::lay_out_day(&core_in, day_start, day_end);
        let actual = lay_out_day(&spans, day_start, day_end);
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected.iter()) {
            assert_eq!(a.idx, e.idx);
            assert_eq!(a.column, e.column);
            assert_eq!(a.columns, e.columns);
            assert!((a.top - e.top).abs() < 1e-6);
            assert!((a.height - e.height).abs() < 1e-6);
        }
    }

    #[test]
    fn zoom_clamping_wheel_pinch_and_scroll() {
        assert_eq!(clamp_hour_px(HOUR_PX_MAX * 3.0), HOUR_PX_MAX);
        assert_eq!(clamp_hour_px(1.0), HOUR_PX_MIN);
        assert_eq!(clamp_hour_px(73.4), 73.4);
        assert_eq!(HOUR_PX_DEFAULT, 70.0);

        let taller = hour_px_after_wheel(70.0, -100.0);
        let shorter = hour_px_after_wheel(70.0, 100.0);
        assert!(taller > 70.0 && shorter < 70.0);
        assert!((taller / 70.0 - 70.0 / shorter).abs() < 1e-6);
        assert!(hour_px_after_wheel(70.0, -2.0) > 70.0);

        assert_eq!(hour_px_after_pinch(70.0, 1.5), 105.0);
        assert_eq!(hour_px_after_pinch(120.0, 0.5), 60.0);
        assert_eq!(hour_px_after_pinch(70.0, 0.5), HOUR_PX_MIN);
        assert_eq!(hour_px_after_pinch(70.0, 4.0), HOUR_PX_MAX);

        assert_eq!(hour_px_stepped(80.0, 1), 100.0);
        assert_eq!(hour_px_stepped(100.0, -1), 80.0);
        assert_eq!(hour_px_stepped(HOUR_PX_MAX, 1), HOUR_PX_MAX);
        assert_eq!(hour_px_stepped(HOUR_PX_MIN, -1), HOUR_PX_MIN);

        assert_eq!(hour_px_fitting(792.0, 10.0), 79.0);
        assert_eq!(hour_px_fitting(600.0, 18.0), HOUR_PX_MIN);
        assert_eq!(hour_px_fitting(1200.0, 2.0), HOUR_PX_MAX);

        assert_eq!(scroll_top_keeping(400.0, 230.0, 70.0, 140.0), 1030.0);
        assert_eq!(scroll_top_keeping(0.0, 100.0, 140.0, 70.0), 0.0);
    }
}
