//! An event's location, opened on a map (Settings → General, "Clicking a
//! location"; [`crate::settings::LocationClick`]).
//!
//! Two ways to open it, besides the popover's third, copying it. The setting
//! is what a left click does; the location's right-click menu offers both
//! opening and copying whatever it says, and its "Open on a map" under a
//! click set to copy is the map window wherever one can be made:
//!
//! - **A map window**, the default on Omarchy: the desktop's web map in a
//!   browser app window of its own (no tabs, no address bar), floating and
//!   centred over the calendar at half the display each way, so a glance at
//!   where a meeting is leaves the calendar where it was rather than putting
//!   a browser tab in front of it. A quarter of the screen, in the screen's
//!   own shape.
//! - **The default map**, everywhere else and wherever the window cannot be
//!   made: a `geo:` link on Linux, which the desktop hands to whatever it
//!   maps (KDE's handlers pass it on to a web map; a map application opens
//!   it in its own window), and Apple Maps on macOS. A Linux desktop with
//!   nothing claiming `geo:` gets OpenStreetMap's search in the browser.
//!
//! **Which web map**: the desktop's. A KDE geo handler's entry names the page
//! it sends a search to (`--query-template "https://www.google.com/maps/
//! search/<Q>"` for Google Maps, Omarchy's default), and the window opens that
//! page, so the window and the default map always agree. A handler that is a
//! map *application* has a window of its own and gets the link; an entry this
//! cannot read is not guessed at.
//!
//! **How the window is placed**: by a Hyprland rule declared before the
//! browser starts, not by moving the window once it appears. A browser that is
//! already running opens the page in a window of its own process, so a rule
//! keyed on the pid it was started as never sees it, and a window floated
//! after it mapped has first been tiled among the reader's windows. The rule
//! matches the class Chromium gives an app window,
//! `chrome-<host>_<path, "/" as "_">-<profile>` (the place is in the path for
//! Google's page, so the rule names only the part before it), and a rule's
//! class must match the *whole* class, so the pattern is `^.*<part>.*$`. A size
//! in percent is not understood (measured, Hyprland 0.57.2: "50%" of
//! 1280×900 came out 1050×880), so the size is worked out here from the
//! focused monitor. Declaring the rule again under the same name replaces it,
//! so one name serves every open. Without Hyprland, its Lua `hl.window_rule`,
//! or Omarchy's `omarchy-launch-webapp`, there is nothing to float a window
//! with, and the default map opens instead.
//!
//! Nothing here logs the place: it leaves once, in the page's address on the
//! browser's argv or in the link the opener is handed, which is the point.
//!
//! Split as in `browser`: every decision is a pure function over what the
//! desktop answered, tested as a table; [`Desktop`] is the asking and the
//! starting, and the real one is the untested half.

use std::path::PathBuf;

use crate::settings::LocationClick;

/// A location longer than this is a note, not a place, and no map is asked.
pub(crate) const MAX_PLACE: usize = 500;
/// Of the display's width, and of its height.
const FRACTION: f64 = 0.5;
/// A map narrower than this is mostly its own side panel, so a small display
/// gives it more of itself.
const MIN_WIDTH: f64 = 960.0;
/// Never more of the display than this, each way.
const MOST: f64 = 0.9;
/// The rule's name, declared again on every open.
pub(crate) const RULE_NAME: &str = "omacal-map";
/// Where a place opens when the desktop maps nothing.
pub(crate) const OSM_TEMPLATE: &str = "https://www.openstreetmap.org/search?query=<Q>";
const GEO: &str = "geo:0,0?q=";
const APPLE_MAPS: &str = "maps://?q=";

/// The place a map is asked for: the location on one line, its runs of space
/// and line breaks made one space (a location is often a room on one line and
/// the street on the next). `None` for a location no map could be asked:
/// empty, too long to be a place, or a link, which is a meeting's and is
/// copied as it always was.
pub(crate) fn place(location: &str) -> Option<String> {
    let one = location.split_whitespace().collect::<Vec<_>>().join(" ");
    let one: String = one.chars().filter(|c| !c.is_control()).collect();
    if one.is_empty() || one.chars().count() > MAX_PLACE || one.contains("://") {
        return None;
    }
    Some(one)
}

/// Percent-encoded throughout: everything but RFC 3986's unreserved
/// characters, so the result is one path segment or one query value whatever
/// the place holds.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The query as a `geo:` link carries it: [`encode`]'s, less a comma and a
/// slash. KDE's handlers decode the query only part of the way and encode
/// the result again, so an encoded comma reached the map as the five
/// characters `%252C` (measured with the Google Maps and OpenStreetMap
/// handlers); every other reader decodes either form.
pub(crate) fn geo_link(place: &str) -> String {
    format!("{GEO}{}", encode(place).replace("%2C", ",").replace("%2F", "/"))
}

/// Apple Maps' own scheme, which Maps answers on every macOS; an
/// `https://maps.apple.com` link would go to the default browser first.
pub(crate) fn apple_maps_link(place: &str) -> String {
    format!("{APPLE_MAPS}{}", encode(place))
}

/// What answers `geo:` links here, from `xdg-mime query default
/// x-scheme-handler/geo` less its `.desktop`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Handler {
    None,
    /// One of KDE's `*-geo-handler` entries, which pass a search on to a page.
    Web(String),
    /// A map application, with a window of its own.
    App,
}

pub(crate) fn handler(answer: &str) -> Handler {
    let h = answer.trim().trim_end_matches(".desktop");
    if h.is_empty() {
        Handler::None
    } else if h.strip_suffix("-geo-handler").is_some_and(|stem| {
        !stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    }) {
        Handler::Web(h.to_string())
    } else {
        Handler::App
    }
}

/// Where a handler's own entry is looked for, nearest first: the XDG data
/// folders' `applications`.
pub(crate) fn entry_paths(handler: &str, data_home: Option<&str>, home: Option<&str>, data_dirs: Option<&str>) -> Vec<PathBuf> {
    let home_dir = data_home
        .filter(|d| !d.is_empty())
        .map(str::to_string)
        .or_else(|| home.filter(|h| !h.is_empty()).map(|h| format!("{h}/.local/share")));
    let dirs = data_dirs.filter(|d| !d.is_empty()).unwrap_or("/usr/local/share:/usr/share");
    home_dir
        .into_iter()
        .chain(dirs.split(':').filter(|d| !d.is_empty()).map(str::to_string))
        .map(|d| PathBuf::from(format!("{}/applications/{handler}.desktop", d.trim_end_matches('/'))))
        .collect()
}

/// The page a KDE geo handler sends a search to, `<Q>` where the place goes:
/// the argument after `--query-template` on its `Exec` line. `None` for an
/// entry with none, or one this cannot fill in.
pub(crate) fn query_template(entry: &str) -> Option<String> {
    let exec = entry.lines().find_map(|l| l.strip_prefix("Exec="))?;
    let (_, rest) = exec.split_once("--query-template")?;
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim_start();
    let template = match rest.chars().next()? {
        q @ ('"' | '\'') => rest[1..].split(q).next()?,
        _ => rest.split_whitespace().next()?,
    };
    valid_template(template).then(|| template.to_string())
}

/// An `https` page with one `<Q>`, nothing that would need quoting, and no
/// other angle bracket.
fn valid_template(t: &str) -> bool {
    let Some(rest) = t.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("");
    !host.is_empty()
        && rest.len() > host.len()
        && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
        && !t.chars().any(|c| c.is_whitespace() || c.is_control() || "\"'\\".contains(c))
        && t.matches("<Q>").count() == 1
        && !t.replace("<Q>", "").contains(['<', '>'])
}

/// The page for a place.
pub(crate) fn page_url(template: &str, place: &str) -> Option<String> {
    valid_template(template).then(|| template.replace("<Q>", &encode(place)))
}

/// What the class of a Chromium app window for this page holds, up to where
/// the place starts: host, `_`, and the path with `_` for each `/`. `None`
/// for one holding anything a rule's pattern would have to escape beyond a
/// dot, which no known map's does.
pub(crate) fn class_part(template: &str) -> Option<String> {
    if !valid_template(template) {
        return None;
    }
    let head = template.split("<Q>").next()?.strip_prefix("https://")?;
    let (host, path) = head.split_at(head.find('/')?);
    let path = path.split(['?', '#']).next()?;
    let part = format!("{host}_{}", path.replace('/', "_"));
    part.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)).then_some(part)
}

/// The window's size on the display with the keyboard, from `hyprctl
/// monitors -j`: [`FRACTION`] of it each way, in layout pixels (the
/// monitor's own over its scale; a turned monitor its other way round).
pub(crate) fn window_box(monitors: &serde_json::Value) -> Option<(u32, u32)> {
    let usable: Vec<&serde_json::Value> = monitors
        .as_array()?
        .iter()
        .filter(|m| ["width", "height", "scale"].iter().all(|k| m[k].as_f64().is_some_and(|n| n > 0.0)))
        .collect();
    let m = usable.iter().find(|m| m["focused"].as_bool() == Some(true)).or(usable.first())?;
    let scale = m["scale"].as_f64()?;
    let (mut width, mut height) = (m["width"].as_f64()? / scale, m["height"].as_f64()? / scale);
    if m["transform"].as_i64().unwrap_or(0) % 2 == 1 {
        std::mem::swap(&mut width, &mut height);
    }
    let share = (MIN_WIDTH / width).clamp(FRACTION, MOST);
    let (w, h) = ((width * share).round() as u32, (height * share).round() as u32);
    (w >= 200 && h >= 150).then_some((w, h))
}

/// The rule, as `hyprctl eval` runs it. Only a dot of the class needs
/// escaping ([`class_part`]), and twice: once for Lua's string, once for the
/// pattern.
pub(crate) fn rule_lua(part: &str, (w, h): (u32, u32)) -> String {
    let pattern = format!("^.*{}.*$", part.replace('.', "\\\\."));
    format!(
        "hl.window_rule({{ name = \"{RULE_NAME}\", match = {{ class = \"{pattern}\" }}, float = true, center = true, size = {{ {w}, {h} }} }})"
    )
}

/// What this module asks of the desktop, and what it starts. The real one is
/// [`RealDesktop`]; a test hands in its own and watches.
pub(crate) trait Desktop {
    /// A command's stdout, when it ran and exited 0.
    fn ask(&self, cmd: &str, args: &[&str]) -> Option<String>;
    fn read(&self, path: &std::path::Path) -> Option<String>;
    fn env(&self, key: &str) -> Option<String>;
    /// Whether `program` is on `PATH`.
    fn has(&self, program: &str) -> bool;
    /// Starts a program and leaves it running.
    fn start(&self, cmd: &str, args: &[&str]) -> std::io::Result<()>;
    /// Hands a link [`geo_link`] or [`apple_maps_link`] made to the system opener.
    fn open_map_link(&self, link: &str) -> std::io::Result<()>;
    /// Opens a web page in the browser.
    fn open_web(&self, url: &str) -> std::io::Result<()>;
}

/// Opens `location` the way `choice` says: the default map for `MapApp`, and
/// otherwise the map window where it can be made. `Copy` is a click that
/// copies, so the only way here under it is the right-click menu's "Open on
/// a map", which gets the best map this desktop has. `macos` is the
/// platform, passed in so both arms are tested on the Linux-only CI.
pub(crate) fn open_location(location: &str, choice: LocationClick, macos: bool, d: &dyn Desktop) -> std::io::Result<()> {
    let place = place(location)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a place a map could be asked for"))?;
    if macos {
        return d.open_map_link(&apple_maps_link(&place));
    }
    if choice != LocationClick::MapApp && open_window(&place, d).is_some() {
        return Ok(());
    }
    match handler(&d.ask("xdg-mime", &["query", "default", "x-scheme-handler/geo"]).unwrap_or_default()) {
        Handler::None => d.open_web(&page_url(OSM_TEMPLATE, &place).expect("the fallback template is valid")),
        Handler::Web(_) | Handler::App => d.open_map_link(&geo_link(&place)),
    }
}

/// The map window, or `None` where it cannot be made here and the default
/// map should open instead. The rule is declared before the browser starts.
fn open_window(place: &str, d: &dyn Desktop) -> Option<()> {
    if d.env("HYPRLAND_INSTANCE_SIGNATURE").is_none_or(|s| s.is_empty()) || !d.has("omarchy-launch-webapp") {
        return None;
    }
    let template = match handler(&d.ask("xdg-mime", &["query", "default", "x-scheme-handler/geo"]).unwrap_or_default()) {
        Handler::None => OSM_TEMPLATE.to_string(),
        Handler::App => return None,
        Handler::Web(name) => {
            let paths = entry_paths(
                &name,
                d.env("XDG_DATA_HOME").as_deref(),
                d.env("HOME").as_deref(),
                d.env("XDG_DATA_DIRS").as_deref(),
            );
            query_template(&paths.iter().find_map(|p| d.read(p))?)?
        }
    };
    let (url, part) = (page_url(&template, place)?, class_part(&template)?);
    let monitors: serde_json::Value = serde_json::from_str(&d.ask("hyprctl", &["monitors", "-j"])?).ok()?;
    let rule = rule_lua(&part, window_box(&monitors)?);
    if d.ask("hyprctl", &["eval", &rule])?.trim() != "ok" {
        return None;
    }
    d.start("omarchy-launch-webapp", &[&url]).ok()
}

/// The desktop as it is, every child started without this process's own
/// environment ([`crate::browser::desktop_command`]).
pub(crate) struct RealDesktop;

impl Desktop for RealDesktop {
    fn ask(&self, cmd: &str, args: &[&str]) -> Option<String> {
        let out = crate::browser::desktop_command(cmd)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }
    fn read(&self, path: &std::path::Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }
    fn has(&self, program: &str) -> bool {
        std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
    }
    fn start(&self, cmd: &str, args: &[&str]) -> std::io::Result<()> {
        let mut command = crate::browser::desktop_command(cmd);
        command.args(args).stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        crate::browser::launch(&mut command)
    }
    fn open_map_link(&self, link: &str) -> std::io::Result<()> {
        crate::browser::open_map_link(link)
    }
    fn open_web(&self, url: &str) -> std::io::Result<()> {
        crate::browser::open_external(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// Omarchy's own Google Maps handler, as `/usr/share/applications` ships it.
    const GOOGLE_ENTRY: &str = "[Desktop Entry]\nName=Google Maps\n\
        Exec=kde-geo-uri-handler --coordinate-template \"https://www.google.com/maps/@<LAT>,<LON>,<Z>z\" \
        --query-template \"https://www.google.com/maps/search/<Q>\" --fallback \"https://www.google.com/maps/\" %u\n";
    const MONITORS: &str = r#"[{"name":"DP-6","width":2560,"height":720,"scale":2,"transform":0,"focused":false},
        {"name":"DP-5","width":6144,"height":3456,"scale":2,"transform":0,"focused":true}]"#;

    #[test]
    fn a_place_is_the_location_on_one_line_and_a_link_is_none() {
        assert_eq!(place("  Harbour Hall\n12 Quay St  ").as_deref(), Some("Harbour Hall 12 Quay St"));
        assert_eq!(place("Room\t4A\r\n").as_deref(), Some("Room 4A"));
        assert_eq!(place("   \n"), None);
        assert_eq!(place("https://zoom.us/j/1"), None);
        assert_eq!(place("Room 4A, or https://meet.google.com/abc"), None);
        assert_eq!(place(&"a".repeat(MAX_PLACE)).as_deref().map(str::len), Some(MAX_PLACE));
        assert_eq!(place(&"a".repeat(MAX_PLACE + 1)), None);
    }

    #[test]
    fn a_geo_link_keeps_commas_and_slashes_and_encodes_the_rest() {
        assert_eq!(
            geo_link("2029 E Example Ridge, Anytown, WI 53000"),
            "geo:0,0?q=2029%20E%20Example%20Ridge,%20Anytown,%20WI%2053000"
        );
        assert_eq!(geo_link("Unit 4/12 O'Neil St #2 & Co"), "geo:0,0?q=Unit%204/12%20O%27Neil%20St%20%232%20%26%20Co");
        assert_eq!(geo_link("Café"), "geo:0,0?q=Caf%C3%A9");
    }

    #[test]
    fn apple_maps_gets_the_place_wholly_encoded() {
        assert_eq!(apple_maps_link("1 Infinite Loop, Cupertino"), "maps://?q=1%20Infinite%20Loop%2C%20Cupertino");
    }

    #[test]
    fn only_kdes_geo_handlers_are_web_maps() {
        assert_eq!(handler("google-maps-geo-handler.desktop\n"), Handler::Web("google-maps-geo-handler".into()));
        assert_eq!(handler("openstreetmap-geo-handler.desktop"), Handler::Web("openstreetmap-geo-handler".into()));
        assert_eq!(handler("org.gnome.Maps.desktop"), Handler::App);
        assert_eq!(handler("-geo-handler.desktop"), Handler::App);
        assert_eq!(handler("evil/../x-geo-handler.desktop"), Handler::App);
        assert_eq!(handler(""), Handler::None);
        assert_eq!(handler("\n"), Handler::None);
    }

    #[test]
    fn a_handlers_entry_is_looked_for_in_the_xdg_data_folders_nearest_first() {
        let paths = entry_paths("g-geo-handler", None, Some("/home/u"), None);
        assert_eq!(paths, vec![
            PathBuf::from("/home/u/.local/share/applications/g-geo-handler.desktop"),
            PathBuf::from("/usr/local/share/applications/g-geo-handler.desktop"),
            PathBuf::from("/usr/share/applications/g-geo-handler.desktop"),
        ]);
        let paths = entry_paths("g-geo-handler", Some("/d/"), Some("/home/u"), Some("/a:/b/"));
        assert_eq!(paths, vec![
            PathBuf::from("/d/applications/g-geo-handler.desktop"),
            PathBuf::from("/a/applications/g-geo-handler.desktop"),
            PathBuf::from("/b/applications/g-geo-handler.desktop"),
        ]);
    }

    #[test]
    fn the_query_template_is_read_off_the_exec_line_in_each_spelling() {
        assert_eq!(query_template(GOOGLE_ENTRY).as_deref(), Some("https://www.google.com/maps/search/<Q>"));
        assert_eq!(
            query_template("Exec=h --query-template='https://osm.org/search?query=<Q>' %u").as_deref(),
            Some("https://osm.org/search?query=<Q>")
        );
        assert_eq!(
            query_template("Exec=h --query-template https://osm.org/search?query=<Q> %u").as_deref(),
            Some("https://osm.org/search?query=<Q>")
        );
        // cartes.app's takes the whole link, which this cannot fill in.
        assert_eq!(query_template("Exec=h --query-template \"https://cartes.app/?geo=<URI>\" %u"), None);
        assert_eq!(query_template("Exec=h --query-template \"http://maps.example/<Q>\" %u"), None);
        assert_eq!(query_template("Exec=h --coordinate-template \"https://x/<LAT>\" %u"), None);
        assert_eq!(query_template("Name=no exec line"), None);
    }

    #[test]
    fn the_page_and_the_class_part_come_from_the_template() {
        let google = "https://www.google.com/maps/search/<Q>";
        assert_eq!(
            page_url(google, "Harbour Hall, 12 Quay St").as_deref(),
            Some("https://www.google.com/maps/search/Harbour%20Hall%2C%2012%20Quay%20St")
        );
        assert_eq!(class_part(google).as_deref(), Some("www.google.com__maps_search_"));
        assert_eq!(class_part(OSM_TEMPLATE).as_deref(), Some("www.openstreetmap.org__search"));
        assert_eq!(page_url("https://x/<Q>/<Q>", "a"), None);
        assert_eq!(class_part("https://x/<Q>/<Q>"), None);
        assert_eq!(class_part("https://x/a%20b/<Q>"), None);
    }

    #[test]
    fn the_window_is_half_the_focused_display_each_way_in_layout_pixels() {
        let m: serde_json::Value = serde_json::from_str(MONITORS).unwrap();
        assert_eq!(window_box(&m), Some((1536, 864)));
        // A small display gives the map more of itself, up to nine tenths.
        let small = serde_json::json!([{ "width": 1280, "height": 800, "scale": 1, "focused": true }]);
        assert_eq!(window_box(&small), Some((960, 600)));
        let tiny = serde_json::json!([{ "width": 1000, "height": 700, "scale": 1, "focused": true }]);
        assert_eq!(window_box(&tiny), Some((900, 630)));
        // A turned display is its other way round; no monitor focused takes the first.
        let turned = serde_json::json!([{ "width": 3840, "height": 2160, "scale": 1, "transform": 1 }]);
        assert_eq!(window_box(&turned), Some((1080, 1920)));
        assert_eq!(window_box(&serde_json::json!([{ "width": 0, "height": 0, "scale": 1 }])), None);
        assert_eq!(window_box(&serde_json::json!({})), None);
    }

    #[test]
    fn the_rule_floats_centres_and_sizes_the_whole_class() {
        assert_eq!(
            rule_lua("www.google.com__maps_search_", (1536, 864)),
            r#"hl.window_rule({ name = "omacal-map", match = { class = "^.*www\\.google\\.com__maps_search_.*$" }, float = true, center = true, size = { 1536, 864 } })"#
        );
    }

    /// A desktop that answers from a table and writes down what was done to it.
    #[derive(Default)]
    struct Fake {
        answers: HashMap<String, String>,
        files: HashMap<PathBuf, String>,
        env: HashMap<&'static str, &'static str>,
        launcher: bool,
        done: RefCell<Vec<String>>,
    }

    impl Fake {
        fn omarchy() -> Self {
            let mut f = Fake { launcher: true, ..Default::default() };
            f.env.insert("HYPRLAND_INSTANCE_SIGNATURE", "sig");
            f.env.insert("HOME", "/home/u");
            f.answers.insert("xdg-mime query default x-scheme-handler/geo".into(), "google-maps-geo-handler.desktop\n".into());
            f.files.insert("/usr/share/applications/google-maps-geo-handler.desktop".into(), GOOGLE_ENTRY.into());
            f.answers.insert("hyprctl monitors -j".into(), MONITORS.into());
            f.answers.insert("hyprctl eval *".into(), "ok".into());
            f
        }
        fn done(&self) -> Vec<String> {
            self.done.borrow().clone()
        }
    }

    impl Desktop for Fake {
        fn ask(&self, cmd: &str, args: &[&str]) -> Option<String> {
            let line = format!("{cmd} {}", args.join(" "));
            if cmd == "hyprctl" && args.first() == Some(&"eval") {
                self.done.borrow_mut().push(format!("rule {}", args[1]));
                return self.answers.get("hyprctl eval *").cloned();
            }
            self.answers.get(&line).cloned()
        }
        fn read(&self, path: &std::path::Path) -> Option<String> {
            self.files.get(path).cloned()
        }
        fn env(&self, key: &str) -> Option<String> {
            self.env.get(key).map(|v| v.to_string())
        }
        fn has(&self, program: &str) -> bool {
            program == "omarchy-launch-webapp" && self.launcher
        }
        fn start(&self, cmd: &str, args: &[&str]) -> std::io::Result<()> {
            self.done.borrow_mut().push(format!("start {cmd} {}", args.join(" ")));
            Ok(())
        }
        fn open_map_link(&self, link: &str) -> std::io::Result<()> {
            self.done.borrow_mut().push(format!("link {link}"));
            Ok(())
        }
        fn open_web(&self, url: &str) -> std::io::Result<()> {
            self.done.borrow_mut().push(format!("web {url}"));
            Ok(())
        }
    }

    const HOME: &str = "Harbour Hall\n12 Quay St";
    const GEO_HOME: &str = "link geo:0,0?q=Harbour%20Hall%2012%20Quay%20St";

    #[test]
    fn on_omarchy_the_map_window_is_ruled_first_and_then_started() {
        let d = Fake::omarchy();
        open_location(HOME, LocationClick::MapWindow, false, &d).unwrap();
        assert_eq!(d.done(), vec![
            format!("rule {}", rule_lua("www.google.com__maps_search_", (1536, 864))),
            "start omarchy-launch-webapp https://www.google.com/maps/search/Harbour%20Hall%2012%20Quay%20St".to_string(),
        ]);
    }

    /// The right-click menu's "Open on a map" while a click copies: the
    /// window too, not the browser tab the default map would be.
    #[test]
    fn set_to_copy_the_menus_map_is_the_window_still() {
        let d = Fake::omarchy();
        open_location(HOME, LocationClick::Copy, false, &d).unwrap();
        assert_eq!(d.done()[1], "start omarchy-launch-webapp https://www.google.com/maps/search/Harbour%20Hall%2012%20Quay%20St");
        let mut d = Fake::omarchy();
        d.launcher = false;
        open_location(HOME, LocationClick::Copy, false, &d).unwrap();
        assert_eq!(d.done(), vec![GEO_HOME.to_string()]);
    }

    #[test]
    fn with_nothing_mapping_geo_the_window_opens_openstreetmap() {
        let mut d = Fake::omarchy();
        d.answers.insert("xdg-mime query default x-scheme-handler/geo".into(), "\n".into());
        open_location(HOME, LocationClick::MapWindow, false, &d).unwrap();
        assert_eq!(d.done()[1], "start omarchy-launch-webapp https://www.openstreetmap.org/search?query=Harbour%20Hall%2012%20Quay%20St");
    }

    #[test]
    fn the_handlers_entry_in_the_data_home_wins_over_the_systems() {
        let mut d = Fake::omarchy();
        d.files.insert(
            "/home/u/.local/share/applications/google-maps-geo-handler.desktop".into(),
            "Exec=h --query-template \"https://maps.example/find/<Q>\" %u".into(),
        );
        open_location("Pier 4", LocationClick::MapWindow, false, &d).unwrap();
        assert_eq!(d.done()[1], "start omarchy-launch-webapp https://maps.example/find/Pier%204");
    }

    /// One way the desktop differs from [`Fake::omarchy`].
    type Change = fn(&mut Fake);

    /// Every way the window cannot be made ends at the default map, which is
    /// the `geo:` link while anything claims it, and never at an error.
    #[test]
    fn where_the_window_cannot_be_made_the_default_map_opens() {
        let cases: [(&str, Change); 6] = [
            ("no Hyprland", |d: &mut Fake| { d.env.remove("HYPRLAND_INSTANCE_SIGNATURE"); }),
            ("no launcher", |d: &mut Fake| d.launcher = false),
            ("a map app", |d: &mut Fake| {
                d.answers.insert("xdg-mime query default x-scheme-handler/geo".into(), "org.gnome.Maps.desktop".into());
            }),
            ("an entry nowhere", |d: &mut Fake| d.files.clear()),
            ("no monitors", |d: &mut Fake| { d.answers.remove("hyprctl monitors -j"); }),
            ("no Lua rule", |d: &mut Fake| {
                d.answers.insert("hyprctl eval *".into(), "error: unknown request".into());
            }),
        ];
        for (why, change) in cases {
            let mut d = Fake::omarchy();
            change(&mut d);
            open_location(HOME, LocationClick::MapWindow, false, &d).unwrap();
            let done = d.done();
            assert_eq!(done.last().map(String::as_str), Some(GEO_HOME), "{why}: {done:?}");
            assert!(!done.iter().any(|x| x.starts_with("start")), "{why}: {done:?}");
        }
    }

    #[test]
    fn the_default_map_is_the_geo_link_or_openstreetmap_and_never_the_window() {
        let d = Fake::omarchy();
        open_location(HOME, LocationClick::MapApp, false, &d).unwrap();
        assert_eq!(d.done(), vec![GEO_HOME.to_string()]);

        let mut d = Fake::omarchy();
        d.answers.remove("xdg-mime query default x-scheme-handler/geo");
        open_location(HOME, LocationClick::MapApp, false, &d).unwrap();
        assert_eq!(d.done(), vec!["web https://www.openstreetmap.org/search?query=Harbour%20Hall%2012%20Quay%20St".to_string()]);
    }

    #[test]
    fn on_macos_every_choice_is_apple_maps() {
        for choice in [LocationClick::MapWindow, LocationClick::MapApp, LocationClick::Copy] {
            let d = Fake::omarchy();
            open_location(HOME, choice, true, &d).unwrap();
            assert_eq!(d.done(), vec!["link maps://?q=Harbour%20Hall%2012%20Quay%20St".to_string()]);
        }
    }

    #[test]
    fn a_link_or_an_empty_location_opens_nothing() {
        let d = Fake::omarchy();
        assert!(open_location("https://zoom.us/j/1", LocationClick::MapWindow, false, &d).is_err());
        assert!(open_location(" ", LocationClick::MapApp, true, &d).is_err());
        assert!(d.done().is_empty());
    }
}
