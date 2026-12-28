//! The tray icon as today's date.
//!
//! A tray host on Linux draws icons and nothing else — there is no text
//! beside one, which is why `apply` sets a title only on macOS — so a date in
//! the tray has to *be* the icon, the way a calendar's icon has always shown
//! one (asked for 2026-09-04).
//!
//! Thirty-one images, rendered once by `icons/date/make.sh` and committed, in
//! the mark's own periwinkle so the tray still reads as this app's. Embedded
//! at compile time via `include_bytes!` and decoded to RGBA via `png::Decoder`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RgbaIcon {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl RgbaIcon {
    #[cfg(test)]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
    #[cfg(test)]
    pub fn width(&self) -> u32 {
        self.width
    }
    #[cfg(test)]
    pub fn height(&self) -> u32 {
        self.height
    }
}

fn decode_png(bytes: &[u8]) -> RgbaIcon {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().expect("embedded icon PNG header");
    let mut buf = vec![0; reader.output_buffer_size().expect("PNG output size")];
    let info = reader.next_frame(&mut buf).expect("embedded icon PNG frame");
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => raw
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => raw
            .iter()
            .flat_map(|&g| [g, g, g, 255])
            .collect(),
        other => panic!("unexpected PNG color type {other:?}"),
    };
    RgbaIcon {
        rgba,
        width: info.width,
        height: info.height,
    }
}

/// The mark itself: what the tray wears when the date is switched off, and
/// the only icon it wore before this module existed.
pub(crate) fn mark() -> RgbaIcon {
    decode_png(include_bytes!("../../icons/tray.png"))
}

/// The icon for a day of the month, `1..=31`. Anything else is the mark,
/// which is a state no clock produces and no reason to panic over.
pub(crate) fn icon_for(day: u32) -> RgbaIcon {
    let bytes: &[u8] = match day {
        1 => include_bytes!("../../icons/date/date-01.png"),
        2 => include_bytes!("../../icons/date/date-02.png"),
        3 => include_bytes!("../../icons/date/date-03.png"),
        4 => include_bytes!("../../icons/date/date-04.png"),
        5 => include_bytes!("../../icons/date/date-05.png"),
        6 => include_bytes!("../../icons/date/date-06.png"),
        7 => include_bytes!("../../icons/date/date-07.png"),
        8 => include_bytes!("../../icons/date/date-08.png"),
        9 => include_bytes!("../../icons/date/date-09.png"),
        10 => include_bytes!("../../icons/date/date-10.png"),
        11 => include_bytes!("../../icons/date/date-11.png"),
        12 => include_bytes!("../../icons/date/date-12.png"),
        13 => include_bytes!("../../icons/date/date-13.png"),
        14 => include_bytes!("../../icons/date/date-14.png"),
        15 => include_bytes!("../../icons/date/date-15.png"),
        16 => include_bytes!("../../icons/date/date-16.png"),
        17 => include_bytes!("../../icons/date/date-17.png"),
        18 => include_bytes!("../../icons/date/date-18.png"),
        19 => include_bytes!("../../icons/date/date-19.png"),
        20 => include_bytes!("../../icons/date/date-20.png"),
        21 => include_bytes!("../../icons/date/date-21.png"),
        22 => include_bytes!("../../icons/date/date-22.png"),
        23 => include_bytes!("../../icons/date/date-23.png"),
        24 => include_bytes!("../../icons/date/date-24.png"),
        25 => include_bytes!("../../icons/date/date-25.png"),
        26 => include_bytes!("../../icons/date/date-26.png"),
        27 => include_bytes!("../../icons/date/date-27.png"),
        28 => include_bytes!("../../icons/date/date-28.png"),
        29 => include_bytes!("../../icons/date/date-29.png"),
        30 => include_bytes!("../../icons/date/date-30.png"),
        31 => include_bytes!("../../icons/date/date-31.png"),
        _ => return mark(),
    };
    decode_png(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every day of the month has its own image, and each is a real one:
    /// `include_bytes!` embeds at compile time and `decode_png` decodes it,
    /// so a missing or corrupt file fails immediately, and no two days share
    /// a picture.
    #[test]
    fn every_day_has_its_own_icon() {
        let mut seen: Vec<(u32, u32, Vec<u8>)> = Vec::new();
        for day in 1..=31 {
            let img = icon_for(day);
            assert_eq!((img.width(), img.height()), (128, 128), "day {day}");
            seen.push((img.width(), img.height(), img.rgba().to_vec()));
        }
        for i in 0..seen.len() {
            for j in (i + 1)..seen.len() {
                assert_ne!(seen[i].2, seen[j].2, "days {} and {} share an icon", i + 1, j + 1);
            }
        }
    }

    /// Out of range falls back rather than panicking, and the fallback is the
    /// mark — a tray that quietly keeps its old face beats one that dies.
    #[test]
    fn a_day_outside_the_month_is_the_mark() {
        assert_eq!(icon_for(0).rgba(), mark().rgba());
        assert_eq!(icon_for(32).rgba(), mark().rgba());
    }
}
