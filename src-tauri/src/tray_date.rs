//! The tray icon as today's date.
//!
//! A tray host on Linux draws icons and nothing else — there is no text
//! beside one, which is why `apply` sets a title only on macOS — so a date in
//! the tray has to *be* the icon, the way a calendar's icon has always shown
//! one (asked for 2026-09-04).
//!
//! Thirty-one images, rendered once by `icons/date/make.sh` and committed, in
//! the mark's own periwinkle so the tray still reads as this app's. Embedded
//! at compile time by `include_image!`, which decodes them during the build:
//! no font rasterizer in the binary, no text shaping at runtime, and the same
//! glyphs on every machine. A `match` rather than an array because that is
//! what the macro's literal path argument allows, and it is honest about
//! there being exactly thirty-one.

use tauri::image::Image;

/// The mark itself: what the tray wears when the date is switched off, and
/// the only icon it wore before this module existed.
pub(crate) fn mark() -> Image<'static> {
    tauri::include_image!("icons/tray.png")
}

/// The icon for a day of the month, `1..=31`. Anything else is the mark,
/// which is a state no clock produces and no reason to panic over.
pub(crate) fn icon_for(day: u32) -> Image<'static> {
    match day {
        1 => tauri::include_image!("icons/date/date-01.png"),
        2 => tauri::include_image!("icons/date/date-02.png"),
        3 => tauri::include_image!("icons/date/date-03.png"),
        4 => tauri::include_image!("icons/date/date-04.png"),
        5 => tauri::include_image!("icons/date/date-05.png"),
        6 => tauri::include_image!("icons/date/date-06.png"),
        7 => tauri::include_image!("icons/date/date-07.png"),
        8 => tauri::include_image!("icons/date/date-08.png"),
        9 => tauri::include_image!("icons/date/date-09.png"),
        10 => tauri::include_image!("icons/date/date-10.png"),
        11 => tauri::include_image!("icons/date/date-11.png"),
        12 => tauri::include_image!("icons/date/date-12.png"),
        13 => tauri::include_image!("icons/date/date-13.png"),
        14 => tauri::include_image!("icons/date/date-14.png"),
        15 => tauri::include_image!("icons/date/date-15.png"),
        16 => tauri::include_image!("icons/date/date-16.png"),
        17 => tauri::include_image!("icons/date/date-17.png"),
        18 => tauri::include_image!("icons/date/date-18.png"),
        19 => tauri::include_image!("icons/date/date-19.png"),
        20 => tauri::include_image!("icons/date/date-20.png"),
        21 => tauri::include_image!("icons/date/date-21.png"),
        22 => tauri::include_image!("icons/date/date-22.png"),
        23 => tauri::include_image!("icons/date/date-23.png"),
        24 => tauri::include_image!("icons/date/date-24.png"),
        25 => tauri::include_image!("icons/date/date-25.png"),
        26 => tauri::include_image!("icons/date/date-26.png"),
        27 => tauri::include_image!("icons/date/date-27.png"),
        28 => tauri::include_image!("icons/date/date-28.png"),
        29 => tauri::include_image!("icons/date/date-29.png"),
        30 => tauri::include_image!("icons/date/date-30.png"),
        31 => tauri::include_image!("icons/date/date-31.png"),
        _ => mark(),
    }
}

/// What the tray wears: the icon, and whether macOS may colour it.
///
/// `day` is today's, when the date is wanted. macOS has its own place for the
/// date, in the title, so its icon is always the mark.
///
/// One colour means two things (#300). A Linux panel draws the picture as it
/// is given, so it is given a white one. macOS takes a *template*: it keeps
/// only the shape and draws it white or black to suit the menu bar, which a
/// white picture would vanish on when the bar is light.
pub(crate) fn face(day: Option<u32>, white: bool, macos: bool) -> (Image<'static>, bool) {
    let icon = match day {
        Some(day) if !macos => icon_for(day),
        _ => mark(),
    };
    match (white, macos) {
        (false, _) => (icon, false),
        (true, false) => (in_white(&icon), false),
        (true, true) => (icon, true),
    }
}

/// The same picture in white. Recoloured here rather than drawn as another
/// thirty-two files, which would have to be kept in step with these.
fn in_white(icon: &Image<'_>) -> Image<'static> {
    let rgba = icon.rgba().as_chunks::<4>().0.iter().flat_map(|p| [255, 255, 255, p[3]]).collect();
    Image::new_owned(rgba, icon.width(), icon.height())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colours and the see-through-ness of a picture, apart.
    fn split(img: &Image<'_>) -> (Vec<[u8; 3]>, Vec<u8>) {
        img.rgba().as_chunks::<4>().0.iter().map(|p| ([p[0], p[1], p[2]], p[3])).unzip()
    }

    /// #300, whose reporter had the date in the tray: white covers the date
    /// as well as the mark, and only the colour changes, so the edges stay as
    /// smooth as they were drawn.
    #[test]
    fn a_white_icon_is_the_same_shape_in_white() {
        for day in [None, Some(1), Some(31)] {
            let (plain, _) = face(day, false, false);
            let (white, template) = face(day, true, false);
            let ((before, shape), (after, kept)) = (split(&plain), split(&white));
            assert_eq!((white.width(), white.height()), (plain.width(), plain.height()), "{day:?}");
            assert_eq!(kept, shape, "{day:?} changed shape");
            assert!(after.iter().all(|c| *c == [255; 3]), "{day:?} is not all white");
            assert!(before.iter().any(|c| *c != [255; 3]), "{day:?} was white already");
            assert!(!template, "a Linux panel colours nothing");
        }
    }

    /// Off, nothing about the icon changes.
    #[test]
    fn without_it_the_icon_keeps_its_colours() {
        assert_eq!(face(None, false, false).0.rgba(), mark().rgba());
        assert_eq!(face(Some(7), false, false).0.rgba(), icon_for(7).rgba());
        assert!(!face(None, false, false).1 && !face(None, false, true).1);
    }

    /// macOS is handed the shape and told to colour it. Its icon is the mark
    /// even with the date on, which is beside it in the title.
    #[test]
    fn on_macos_the_menu_bar_picks_the_colour() {
        for day in [None, Some(7)] {
            let (icon, template) = face(day, true, true);
            assert!(template, "{day:?}");
            assert_eq!(split(&icon).1, split(&mark()).1, "{day:?}");
            assert_eq!(face(day, false, true).0.rgba(), mark().rgba(), "{day:?}");
        }
    }

    /// Every day of the month has its own image, and each is a real one: the
    /// macro decodes at build time, so a missing or corrupt file is a
    /// compile error, and what is left to check here is that no two days
    /// share a picture — a copy-paste in the match above would show the
    /// wrong date in the tray for a month at a time.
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
