/// Zoom endpoints from `packaging/omarchy-plugin/MeetingPresence.mjs` and
/// `backend/browser.rs`.
pub const ZOOM_HOSTS: &[&str] = &[
    "zoom.us",
    "zoom.com",
    "zoom-x.de",
    "zoomgov.com",
    "zoom.com.cn",
];

/// Microsoft Teams endpoints from `MeetingPresence.mjs`.
pub const TEAMS_HOSTS: &[&str] = &[
    "teams.microsoft.com",
    "teams.cloud.microsoft",
    "teams.live.com",
    "teams.microsoft.us",
    "teams.microsoftonline.cn",
];

pub fn is_zoom_host(host: &str) -> bool {
    host_in(host, ZOOM_HOSTS)
}

pub fn is_teams_host(host: &str) -> bool {
    host_in(host, TEAMS_HOSTS)
}

fn host_in(host: &str, list: &[&str]) -> bool {
    let h = host.to_ascii_lowercase();
    list.iter()
        .any(|z| h == *z || h.ends_with(&format!(".{z}")))
}

fn provider_for_host(host: &str) -> Option<&'static str> {
    if is_zoom_host(host) {
        Some("Zoom")
    } else if host_in(host, &["meet.google.com"]) {
        Some("Google Meet")
    } else if is_teams_host(host) {
        Some("Teams")
    } else if host_in(host, &["webex.com", "webexgov.us"]) {
        Some("Webex")
    } else if host_in(host, &["meet.jit.si"]) {
        Some("Jitsi")
    } else {
        None
    }
}

fn extract_host(url: &str) -> Option<&str> {
    let rest = if let Some(r) = url.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")) {
        let _ = r;
        &url[8..]
    } else {
        let r = url.get(..7).filter(|s| s.eq_ignore_ascii_case("http://"))?;
        let _ = r;
        &url[7..]
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host_port.starts_with('[') {
        host_port.split(']').next()?.trim_start_matches('[')
    } else {
        host_port.split(':').next()?
    };
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

fn find_next_url(text: &str, start_from: usize) -> Option<(usize, usize)> {
    let slice = text.get(start_from..)?;
    let lower = slice.to_ascii_lowercase();
    let https_idx = lower.find("https://");
    let http_idx = lower.find("http://");
    let rel = match (https_idx, http_idx) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };
    let abs_start = start_from + rel;
    let rest = &text[abs_start..];
    let len = rest
        .char_indices()
        .find(|&(_, ch)| ch.is_whitespace() || matches!(ch, ',' | ';' | '<' | '>' | '"' | '\''))
        .map_or(rest.len(), |(idx, _)| idx);
    Some((abs_start, abs_start + len))
}

/// Whether `raw` holds any `http://` or `https://` URL.
pub fn contains_http_url(raw: Option<&str>) -> bool {
    let Some(text) = raw else { return false };
    find_next_url(text, 0).is_some()
}

/// The recognised meeting provider behind one URL (or sentence containing one),
/// or `None`.
pub fn meeting_provider(raw: Option<&str>) -> Option<&'static str> {
    let url = meeting_url(raw)?;
    let host = extract_host(&url)?;
    provider_for_host(host)
}

/// The joinable meeting URL a location or description holds, or `None`.
pub fn meeting_url(raw: Option<&str>) -> Option<String> {
    let text = raw.unwrap_or("").trim();
    if text.is_empty() {
        return None;
    }
    let mut pos = 0;
    while let Some((start, end)) = find_next_url(text, pos) {
        let candidate = &text[start..end];
        let trimmed = candidate.trim_end_matches([')', ',', '.', ';', ':', '!', '?', ']']);
        if let Some(host) = extract_host(trimmed) {
            if provider_for_host(host).is_some() {
                return Some(trimmed.to_string());
            }
        }
        pos = end.max(start + 1);
    }
    None
}

fn strip_separators(s: &str) -> &str {
    let is_sep = |c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '–' | '—' | '-');
    s.trim_matches(is_sep)
}

/// What to print in an event block's meta line.
pub fn location_label(raw: Option<&str>) -> String {
    let text = raw.unwrap_or("").trim();
    if text.is_empty() {
        return String::new();
    }
    let Some((start, end)) = find_next_url(text, 0) else {
        return text.to_string();
    };
    let matched = &text[start..end];
    let left = strip_separators(&text[..start]);
    let right = strip_separators(&text[end..]);
    let without_url = match (left.is_empty(), right.is_empty()) {
        (false, false) => format!("{left}, {right}"),
        (false, true) => left.to_string(),
        (true, false) => right.to_string(),
        (true, true) => String::new(),
    };
    let Some(host) = extract_host(matched) else {
        return if without_url.is_empty() {
            text.to_string()
        } else {
            without_url
        };
    };
    let provider = provider_for_host(host);
    if !without_url.is_empty() {
        if let Some(p) = provider {
            if without_url.eq_ignore_ascii_case(p) {
                return p.to_string();
            }
        }
        return without_url;
    }
    provider.unwrap_or(host).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_zoom_and_teams_variants_and_skips_unrelated_urls() {
        assert_eq!(
            meeting_provider(Some("https://uni.zoom-x.de/j/123456")),
            Some("Zoom")
        );
        assert_eq!(
            meeting_provider(Some("https://gov.teams.microsoft.us/l/meetup-join/abc")),
            Some("Teams")
        );
        assert_eq!(
            meeting_provider(Some("https://acme.webexgov.us/meet/foo")),
            Some("Webex")
        );
        assert_eq!(
            meeting_provider(Some("https://meet.jit.si/standup")),
            Some("Jitsi")
        );
        assert_eq!(
            meeting_provider(Some("https://example.com/agenda")),
            None
        );

        let desc = "Agenda: https://docs.example.com/1 and dial in at https://meet.google.com/abc-defg-hij.";
        assert_eq!(
            meeting_url(Some(desc)).as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        assert_eq!(
            meeting_url(Some(r#"<a href="https://us02web.zoom.us/j/123?pwd=x">Join</a>"#)).as_deref(),
            Some("https://us02web.zoom.us/j/123?pwd=x")
        );
    }

    #[test]
    fn location_label_extracts_places_or_provider() {
        assert_eq!(location_label(None), "");
        assert_eq!(location_label(Some("Room 4 West")), "Room 4 West");
        assert_eq!(
            location_label(Some("https://us02web.zoom.us/j/999")),
            "Zoom"
        );
        assert_eq!(
            location_label(Some("Zoom: https://us02web.zoom.us/j/999")),
            "Zoom"
        );
        assert_eq!(
            location_label(Some("Board room, https://meet.google.com/abc, 3rd floor")),
            "Board room, 3rd floor"
        );
        assert_eq!(
            location_label(Some("https://maps.example.com/pin")),
            "maps.example.com"
        );
        assert!(contains_http_url(Some("See https://example.com")));
        assert!(!contains_http_url(Some("Conference Room A")));
    }
}
