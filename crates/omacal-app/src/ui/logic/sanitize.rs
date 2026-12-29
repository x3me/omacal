use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Text { value: String },
    Link { value: String, href: String },
}

impl Segment {
    pub fn value(&self) -> &str {
        match self {
            Self::Text { value } | Self::Link { value, .. } => value,
        }
    }
}

pub const MAX_DESCRIPTION_LENGTH: usize = 32 * 1024;

const TAGS: &[&str] = &[
    "a", "abbr", "b", "big", "blockquote", "body", "br", "caption", "center", "cite", "code",
    "col", "colgroup", "dd", "del", "dfn", "div", "dl", "dt", "em", "font", "h1", "h2", "h3", "h4",
    "h5", "h6", "head", "hr", "html", "i", "img", "ins", "kbd", "li", "link", "mark", "meta", "ol",
    "p", "pre", "q", "s", "samp", "script", "section", "small", "span", "strike", "strong",
    "style", "sub", "sup", "table", "tbody", "td", "tfoot", "th", "thead", "title", "tr", "tt", "u",
    "ul", "var", "wbr", "xml",
];

fn is_known_tag(name: &str) -> bool {
    name.contains(':') || TAGS.contains(&name)
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn replace_breaks_and_items(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let rest = &input[i..];
        let lower_prefix: String = rest.chars().take(12).collect::<String>().to_ascii_lowercase();
        if lower_prefix.starts_with("<br") {
            let mut j = 3;
            while j < rest.len() && rest.as_bytes()[j].is_ascii_whitespace() {
                j += 1;
            }
            if rest.as_bytes().get(j) == Some(&b'/') {
                j += 1;
            }
            if rest.as_bytes().get(j) == Some(&b'>') {
                out.push('\n');
                i += j + 1;
                continue;
            }
        }
        let mut matched_end_break = false;
        for close_tag in ["</p>", "</div>", "</li>", "</tr>"] {
            if rest.len() >= close_tag.len()
                && rest[..close_tag.len()].eq_ignore_ascii_case(close_tag)
            {
                out.push('\n');
                i += close_tag.len();
                matched_end_break = true;
                break;
            }
        }
        if matched_end_break {
            continue;
        }
        if rest.len() >= 5
            && rest[..3].eq_ignore_ascii_case("</h")
            && matches!(rest.as_bytes()[3], b'1'..=b'6')
            && rest.as_bytes()[4] == b'>'
        {
            out.push('\n');
            i += 5;
            continue;
        }
        if rest.len() >= 3 && rest[..3].eq_ignore_ascii_case("<li") {
            let after_li = rest.as_bytes()[3];
            if after_li == b'>' {
                out.push_str("• ");
                i += 4;
                continue;
            } else if after_li.is_ascii_whitespace() {
                if let Some(gt_rel) = rest[4..].find('>') {
                    if gt_rel <= 200 && !rest[4..4 + gt_rel].contains('<') {
                        out.push_str("• ");
                        i += 4 + gt_rel + 1;
                        continue;
                    }
                }
            }
        }
        out.push('<');
        i += 1;
    }
    out
}

fn find_closing_tag_ci(input: &str, from: usize, tag_name: &str) -> Option<(usize, usize)> {
    let mut pos = from;
    while let Some(rel) = input[pos..].find("</") {
        let lt = pos + rel;
        let after = &input[lt + 2..];
        if after.len() > tag_name.len() && after[..tag_name.len()].eq_ignore_ascii_case(tag_name) {
            let mut k = tag_name.len();
            while k < after.len() && after.as_bytes()[k].is_ascii_whitespace() {
                k += 1;
            }
            if after.as_bytes().get(k) == Some(&b'>') {
                return Some((lt, lt + 2 + k + 1));
            }
        }
        pos = lt + 2;
    }
    None
}

/// Linear-time tag stripper (matching `sanitize.ts`'s `stripTags`).
pub fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let n = input.len();
    let mut unclosed: HashSet<&'static str> = HashSet::new();
    while i < n {
        if input.as_bytes()[i] != b'<' {
            let next_lt = input[i..].find('<').map_or(n, |rel| i + rel);
            out.push_str(&input[i..next_lt]);
            i = next_lt;
            continue;
        }
        if input[i..].starts_with("<!--") {
            if unclosed.contains("-->") {
                break;
            }
            if let Some(rel) = input[i + 4..].find("-->") {
                i = i + 4 + rel + 3;
                continue;
            } else {
                unclosed.insert("-->");
                break;
            }
        }
        if matches!(input.as_bytes().get(i + 1), Some(b'!' | b'?')) {
            if let Some(rel) = input[i + 2..].find('>') {
                i = i + 2 + rel + 1;
                continue;
            } else {
                out.push_str(&input[i..]);
                break;
            }
        }
        let mut j = i + 1;
        let closing = input.as_bytes().get(j) == Some(&b'/');
        if closing {
            j += 1;
        }
        let name_start = j;
        while j < n && j - name_start < 40 {
            let b = input.as_bytes()[j];
            if b.is_ascii_alphanumeric() || b == b':' || b == b'-' {
                j += 1;
            } else {
                break;
            }
        }
        let name = input[name_start..j].to_ascii_lowercase();
        let shaped = name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && (j >= n || matches!(input.as_bytes()[j], b'/' | b'>') || input.as_bytes()[j].is_ascii_whitespace());
        if !shaped || !is_known_tag(&name) {
            out.push('<');
            i += 1;
            continue;
        }
        let Some(close_rel) = input[j..].find('>') else {
            out.push_str(&input[i..]);
            break;
        };
        i = j + close_rel + 1;
        if !closing && (name == "style" || name == "script") {
            let key = if name == "style" { "style" } else { "script" };
            if !unclosed.contains(key) {
                if let Some((_, end_after)) = find_closing_tag_ci(input, i, key) {
                    i = end_after;
                } else {
                    unclosed.insert(key);
                }
            }
        }
    }
    out
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input.as_bytes()[i] != b'&' {
            let next_amp = input[i..].find('&').map_or(input.len(), |r| i + r);
            out.push_str(&input[i..next_amp]);
            i = next_amp;
            continue;
        }
        let rest = &input[i + 1..];
        let Some(semi) = rest.find(';') else {
            out.push_str(&input[i..]);
            break;
        };
        let body = &rest[..semi];
        let valid_body = if let Some(after_hash) = body.strip_prefix('#') {
            if let Some(hex) = after_hash.strip_prefix('x').or_else(|| after_hash.strip_prefix('X'))
            {
                !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
            } else {
                !after_hash.is_empty() && after_hash.bytes().all(|b| b.is_ascii_digit())
            }
        } else {
            !body.is_empty() && body.bytes().all(|b| b.is_ascii_alphabetic())
        };
        if !valid_body {
            out.push('&');
            i += 1;
            continue;
        }
        let replaced = if let Some(after_hash) = body.strip_prefix('#') {
            let parsed = if let Some(hex) =
                after_hash.strip_prefix('x').or_else(|| after_hash.strip_prefix('X'))
            {
                u32::from_str_radix(hex, 16).ok()
            } else {
                after_hash.parse::<u32>().ok()
            };
            match parsed {
                Some(0xA0) => Some(' '),
                Some(code) => char::from_u32(code),
                None => None,
            }
        } else {
            match body.to_ascii_lowercase().as_str() {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => None,
            }
        };
        if let Some(ch) = replaced {
            out.push(ch);
        } else {
            out.push_str(&input[i..i + 1 + semi + 1]);
        }
        i += 1 + semi + 1;
    }
    out
}

fn is_valid_http_href(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && !url
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
}

fn href_of(tag_body: &str) -> Option<String> {
    let bytes = tag_body.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if !tag_body[i..i + 4].eq_ignore_ascii_case("href") {
            i += 1;
            continue;
        }
        if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_' || bytes[i - 1] == b'-') {
            i += 1;
            continue;
        }
        let mut j = i + 4;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if bytes.get(j) != Some(&b'=') {
            i += 1;
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        let raw = if matches!(bytes.get(j), Some(b'"' | b'\'')) {
            let quote = bytes[j];
            let end_rel = tag_body[j + 1..].find(quote as char)?;
            &tag_body[j + 1..j + 1 + end_rel]
        } else {
            let mut end = j;
            while end < bytes.len() && !bytes[end].is_ascii_whitespace() {
                end += 1;
            }
            &tag_body[j..end]
        };
        let decoded = decode_entities(raw);
        let url = decoded.trim();
        return is_valid_http_href(url).then(|| url.to_string());
    }
    None
}

enum Chunk<'a> {
    Text(String),
    Anchor { href: Option<String>, inner: &'a str },
}

fn closing_anchor(input: &str, from: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut i = from;
    while let Some(rel) = input[i..].find('<') {
        let lt = i + rel;
        if bytes.get(lt + 1) == Some(&b'/')
            && bytes.get(lt + 2).is_some_and(|b| b.eq_ignore_ascii_case(&b'a'))
            && bytes
                .get(lt + 3)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>')
        {
            return Some(lt);
        }
        if bytes.get(lt + 1).is_some_and(|b| b.eq_ignore_ascii_case(&b'a'))
            && bytes
                .get(lt + 2)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>')
        {
            return None;
        }
        i = lt + 1;
    }
    None
}

fn split_anchors(input: &str) -> Vec<Chunk<'_>> {
    let mut chunks = Vec::new();
    let mut run = String::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < input.len() {
        let Some(lt_rel) = input[i..].find('<') else {
            run.push_str(&input[i..]);
            break;
        };
        let lt = i + lt_rel;
        let is_anchor = bytes.get(lt + 1).is_some_and(|b| b.eq_ignore_ascii_case(&b'a'))
            && bytes
                .get(lt + 2)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>');
        if !is_anchor {
            run.push_str(&input[i..lt + 1]);
            i = lt + 1;
            continue;
        }
        let tag_end = input[lt..].find('>').map(|r| lt + r);
        let close = tag_end.and_then(|te| closing_anchor(input, te + 1));
        let (Some(te), Some(cl)) = (tag_end, close) else {
            run.push_str(&input[i..lt + 1]);
            i = lt + 1;
            continue;
        };
        run.push_str(&input[i..lt]);
        if !run.is_empty() {
            chunks.push(Chunk::Text(std::mem::take(&mut run)));
        }
        chunks.push(Chunk::Anchor {
            href: href_of(&input[lt + 2..te]),
            inner: &input[te + 1..cl],
        });
        i = input[cl..].find('>').map_or(input.len(), |r| cl + r + 1);
    }
    if !run.is_empty() {
        chunks.push(Chunk::Text(run));
    }
    chunks
}

fn plain_text(raw: &str) -> String {
    let with_breaks = replace_breaks_and_items(raw);
    let stripped = strip_tags(&with_breaks);
    let decoded = decode_entities(&stripped);
    decoded.chars().filter(|&c| !is_bidi_control(c)).collect()
}

fn collapse_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = 0usize;
    for ch in text.chars() {
        if ch == '\n' {
            run += 1;
            if run <= 2 {
                out.push('\n');
            }
        } else {
            run = 0;
            out.push(ch);
        }
    }
    out
}

fn without_trailing_punctuation(mut url: &str) -> &str {
    while let Some(last) = url.chars().last() {
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"') {
            url = &url[..url.len() - last.len_utf8()];
            continue;
        }
        if last == ')' {
            let opens = url.bytes().filter(|&b| b == b'(').count();
            let closes = url.bytes().filter(|&b| b == b')').count();
            if closes > opens {
                url = &url[..url.len() - 1];
                continue;
            }
        }
        break;
    }
    url
}

fn linkify(text: &str) -> Vec<Segment> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut last_index = 0;
    let lower = text.to_ascii_lowercase();
    while last_index < text.len() {
        let https = lower[last_index..].find("https://").map(|r| last_index + r);
        let http = lower[last_index..].find("http://").map(|r| last_index + r);
        let start = match (https, http) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => break,
        };
        if start > last_index {
            out.push(Segment::Text {
                value: text[last_index..start].to_string(),
            });
        }
        let rest = &text[start..];
        let end_rel = rest
            .char_indices()
            .find(|&(_, ch)| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\''))
            .map_or(rest.len(), |(idx, _)| idx);
        let url = without_trailing_punctuation(&rest[..end_rel]);
        out.push(Segment::Link {
            value: url.to_string(),
            href: url.to_string(),
        });
        last_index = start + url.len();
    }
    if last_index < text.len() {
        out.push(Segment::Text {
            value: text[last_index..].to_string(),
        });
    }
    out
}

/// Turn a raw event description into segments safe to render as text and links.
pub fn description_segments(raw: Option<&str>) -> Vec<Segment> {
    let trimmed = raw.unwrap_or("").trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let input = if trimmed.len() > MAX_DESCRIPTION_LENGTH {
        let mut end = MAX_DESCRIPTION_LENGTH;
        while !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        &trimmed[..end]
    } else {
        trimmed
    };

    let mut segments = Vec::new();
    for chunk in split_anchors(input) {
        match chunk {
            Chunk::Anchor { href, inner } => {
                let label = plain_text(inner).trim().to_string();
                if let (Some(href), false) = (href, label.is_empty()) {
                    segments.push(Segment::Link { value: label, href });
                } else if !label.is_empty() {
                    segments.extend(linkify(&label));
                }
            }
            Chunk::Text(raw_text) => {
                segments.extend(linkify(&collapse_newlines(&plain_text(&raw_text))));
            }
        }
    }

    if let Some(Segment::Text { value }) = segments.first_mut() {
        *value = value.trim_start().to_string();
    }
    if let Some(Segment::Text { value }) = segments.last_mut() {
        *value = value.trim_end().to_string();
    }
    segments
        .into_iter()
        .filter(|s| matches!(s, Segment::Link { .. }) || !s.value().is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(raw: Option<&str>) -> String {
        description_segments(raw)
            .into_iter()
            .map(|s| match s {
                Segment::Text { value } | Segment::Link { value, .. } => value,
            })
            .collect()
    }

    #[test]
    fn angle_brackets_and_less_than_stay_literal() {
        assert_eq!(text(Some("From: Alice <alice@corp.com>")), "From: Alice <alice@corp.com>");
        assert_eq!(text(Some("if p99 < 5ms and qps > 100")), "if p99 < 5ms and qps > 100");
        assert_eq!(text(Some("<b>bold</b> and <i>it</i>")), "bold and it");
        assert_eq!(text(Some("Owner: <TBD>")), "Owner: <TBD>");
    }

    #[test]
    fn style_script_and_comments_leave_nothing_behind() {
        assert_eq!(text(Some("<style>p.MsoNormal{margin:0}</style><p>Hi</p>")), "Hi");
        assert_eq!(text(Some("<script>alert(1)</script>after")), "after");
        assert_eq!(text(Some("<!--[if mso]><b>x</b><![endif]-->kept")), "kept");
        assert_eq!(text(Some("before<!-- a note -->after")), "beforeafter");
    }

    #[test]
    fn list_items_and_table_rows_keep_lines() {
        assert_eq!(text(Some("<ul><li>one</li><li>two</li></ul>")), "• one\n• two");
        assert_eq!(text(Some("<table><tr><td>a</td></tr><tr><td>b</td></tr></table>")), "a\nb");
    }

    #[test]
    fn unclosed_anchor_does_not_swallow_next() {
        let out = description_segments(Some(
            r#"<a href="https://x.com">Link<p>para two</p><a href="https://y.com">y</a>"#,
        ));
        let links: Vec<_> = out
            .iter()
            .filter(|s| matches!(s, Segment::Link { .. }))
            .cloned()
            .collect();
        assert_eq!(
            links,
            vec![Segment::Link {
                value: "y".into(),
                href: "https://y.com".into()
            }]
        );
        assert_eq!(
            text(Some(
                r#"<a href="https://x.com">Link<p>para two</p><a href="https://y.com">y</a>"#
            )),
            "Linkpara two\ny"
        );
    }

    #[test]
    fn bidi_controls_are_removed() {
        assert_eq!(text(Some("pay \u{202E}gnp.exe")), "pay gnp.exe");
        assert_eq!(text(Some("pay &#x202e;gnp.exe")), "pay gnp.exe");
    }

    #[test]
    fn link_ends_before_surrounding_punctuation_and_keeps_wikipedia_parens() {
        let href = |raw: &str| {
            description_segments(Some(raw)).into_iter().find_map(|s| match s {
                Segment::Link { href, .. } => Some(href),
                _ => None,
            })
        };
        assert_eq!(href("See https://example.com/a.").as_deref(), Some("https://example.com/a"));
        assert_eq!(href("(https://example.com/foo)").as_deref(), Some("https://example.com/foo"));
        assert_eq!(
            href("https://en.wikipedia.org/wiki/Function_(mathematics)").as_deref(),
            Some("https://en.wikipedia.org/wiki/Function_(mathematics)")
        );
        assert_eq!(text(Some("See https://example.com/a.")), "See https://example.com/a.");
    }

    #[test]
    fn entities_decoded_after_stripping_and_schemes_enforced() {
        assert_eq!(
            text(Some("Tom &amp; Jerry &lt;3 &quot;hi&quot; &#39;x&#39;&nbsp;y")),
            "Tom & Jerry <3 \"hi\" 'x' y"
        );
        assert_eq!(
            text(Some("&lt;script&gt;alert(1)&lt;/script&gt;")),
            "<script>alert(1)</script>"
        );
        assert!(description_segments(Some("javascript:alert(1)"))
            .iter()
            .all(|s| matches!(s, Segment::Text { .. })));
        assert!(description_segments(Some(r#"<a href="javascript:alert(1)">Click</a>"#))
            .iter()
            .all(|s| matches!(s, Segment::Text { .. })));
        assert!(description_segments(Some(r#"<a data-href="https://x.example">no</a>"#))
            .iter()
            .all(|s| matches!(s, Segment::Text { .. })));
    }

    #[test]
    fn named_anchors_keep_destination_and_linear_on_adversarial_input() {
        let out = description_segments(Some(
            r#"See the <a href="https://docs.example.com/x?a=1&amp;b=2">Pre-read</a> first"#,
        ));
        assert_eq!(
            out,
            vec![
                Segment::Text { value: "See the ".into() },
                Segment::Link {
                    value: "Pre-read".into(),
                    href: "https://docs.example.com/x?a=1&b=2".into()
                },
                Segment::Text { value: " first".into() },
            ]
        );

        let big = "<".repeat(200_000);
        assert_eq!(strip_tags(&big).len(), 200_000);
        let styles = "<style>x".repeat(50_000);
        assert_eq!(strip_tags(&styles).len(), 50_000);
    }
}
