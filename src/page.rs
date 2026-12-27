//! Finds the parts of an HTML page that sdcheck reports on: JSON-LD script blocks, canonical
//! links and Open Graph meta tags. This is a tag scanner, not an HTML parser: it skips comments
//! and the bodies of `<script>` and `<style>`, and reads attributes in any quoting style.

use crate::entities;

/// One `<script type="application/ld+json">` block: the line its text starts on and the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub line: usize,
    pub text: String,
}

/// One `<meta property="og:..." content="...">` tag, or the same with `name=`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub key: String,
    pub content: String,
}

/// What a page holds for sdcheck.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub scripts: Vec<Script>,
    pub canonicals: Vec<String>,
    pub og: Vec<Meta>,
}

struct Tag {
    name: String,
    attrs: Vec<(String, String)>,
    /// Index just past the closing `>`, or the end of the input.
    end: usize,
}

impl Tag {
    /// The first attribute called `name`.
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\n' | b'\t' | b'\r' | 0x0c)
}

fn is_name_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b':' | b'_')
}

/// The first index at or after `from` where `h` matches `lit` ignoring ASCII case, or `h.len()`.
fn find_ci(h: &[u8], lit: &[u8], from: usize) -> usize {
    let n = h.len();
    (from..n.saturating_sub(lit.len()) + 1).find(|&i| h[i..i + lit.len()].eq_ignore_ascii_case(lit)).unwrap_or(n)
}

/// Reads the tag whose name starts at `at`, just past its `<`.
///
/// Every index this stops at is an ASCII byte or the end of `h`, so slicing `h` there is
/// always on a character boundary.
fn read_tag(h: &str, at: usize) -> Tag {
    let b = h.as_bytes();
    let n = b.len();
    let mut i = at;
    while i < n && is_name_byte(b[i]) {
        i += 1;
    }
    let name = h[at..i].to_ascii_lowercase();
    let mut attrs = Vec::new();
    loop {
        while i < n && (is_space(b[i]) || b[i] == b'/') {
            i += 1;
        }
        if i >= n {
            break;
        }
        if b[i] == b'>' {
            i += 1;
            break;
        }
        let name_start = i;
        while i < n && !is_space(b[i]) && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let attr_name = h[name_start..i].to_ascii_lowercase();
        while i < n && is_space(b[i]) {
            i += 1;
        }
        let mut value = "";
        if i < n && b[i] == b'=' {
            i += 1;
            while i < n && is_space(b[i]) {
                i += 1;
            }
            if i < n && (b[i] == b'"' || b[i] == b'\'') {
                let quote = b[i];
                let value_start = i + 1;
                i = value_start;
                while i < n && b[i] != quote {
                    i += 1;
                }
                value = &h[value_start..i];
                if i < n {
                    i += 1;
                }
            } else {
                let value_start = i;
                while i < n && !is_space(b[i]) && b[i] != b'>' {
                    i += 1;
                }
                value = &h[value_start..i];
            }
        }
        if attr_name.is_empty() {
            // A stray byte such as a lone `=`; step over it so the loop always advances.
            if i == name_start {
                i += 1;
            }
        } else {
            attrs.push((attr_name, decode_attribute(value)));
        }
    }
    Tag { name, attrs, end: i }
}

/// Decodes HTML character references in an attribute value, as browsers do: named references
/// from the WHATWG table, `&#…;` and `&#x…;`. A legacy named reference without `;` that is
/// followed by `=` or a letter or digit stays as written.
pub fn decode_attribute(s: &str) -> String {
    let b = s.as_bytes();
    let n = b.len();
    let mut out = String::with_capacity(n);
    let mut plain = 0;
    let mut i = 0;
    while i < n {
        if b[i] != b'&' {
            i += 1;
            continue;
        }
        let decoded = if b.get(i + 1) == Some(&b'#') { numeric_at(b, i) } else { named_at(b, i) };
        if let Some((end, text)) = decoded {
            out.push_str(&s[plain..i]);
            out.push_str(&text);
            plain = end;
            i = end;
        } else {
            i += 1;
        }
    }
    out.push_str(&s[plain..]);
    out
}

/// Decodes `&#123;` or `&#x7b;` at `amp`: the index after it and its text.
fn numeric_at(b: &[u8], amp: usize) -> Option<(usize, String)> {
    let mut k = amp + 2;
    let hex = matches!(b.get(k), Some(b'x' | b'X'));
    if hex {
        k += 1;
    }
    let start = k;
    let mut val: u32 = 0;
    while let Some(&c) = b.get(k) {
        let d = if hex { (c as char).to_digit(16) } else { (c as char).to_digit(10) };
        let Some(d) = d else { break };
        val = val.saturating_mul(if hex { 16 } else { 10 }).saturating_add(d);
        k += 1;
    }
    if k == start {
        return None;
    }
    if b.get(k) == Some(&b';') {
        k += 1;
    }
    let c = match val {
        0 | 0xD800..=0xDFFF | 0x110000.. => '\u{FFFD}',
        0x80..=0x9F => windows_1252(val),
        _ => char::from_u32(val).unwrap_or('\u{FFFD}'),
    };
    Some((k, c.to_string()))
}

/// The character a C1 control code point means in a numeric reference, per WHATWG.
fn windows_1252(v: u32) -> char {
    const TABLE: [u32; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D,
        0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A,
        0x0153, 0x9D, 0x017E, 0x0178,
    ];
    char::from_u32(TABLE[(v - 0x80) as usize]).unwrap_or('\u{FFFD}')
}

fn named_value(name: &[u8]) -> Option<&'static str> {
    let name = std::str::from_utf8(name).ok()?;
    entities::NAMED.binary_search_by(|(k, _)| k.cmp(&name)).ok().map(|i| entities::NAMED[i].1)
}

/// Decodes a named reference such as `&amp;` at `amp`: the index after it and its text.
fn named_at(b: &[u8], amp: usize) -> Option<(usize, String)> {
    let from = amp + 1;
    let mut k = from;
    while k < b.len() && k - from < 32 && b[k].is_ascii_alphanumeric() {
        k += 1;
    }
    if k == from {
        return None;
    }
    if b.get(k) == Some(&b';') {
        if let Some(v) = named_value(&b[from..k]) {
            return Some((k + 1, v.to_string()));
        }
    }
    // The longest legacy name, written without `;`, that starts the run of letters.
    let end = (from + 2..=k.min(from + 6)).rev().find(|&end| {
        std::str::from_utf8(&b[from..end]).is_ok_and(|name| entities::NO_SEMICOLON.binary_search(&name).is_ok())
    })?;
    if matches!(b.get(end), Some(c) if *c == b'=' || c.is_ascii_alphanumeric()) {
        return None;
    }
    Some((end, named_value(&b[from..end])?.to_string()))
}

/// Whether a `type` attribute names JSON-LD; it may carry parameters such as `; charset=utf-8`.
fn is_json_ld_type(value: &str) -> bool {
    let cut = value.find(';').unwrap_or(value.len());
    value[..cut].trim().eq_ignore_ascii_case("application/ld+json")
}

/// Whether a `rel` attribute's space-separated tokens include `canonical`.
fn has_canonical_rel(rel: &str) -> bool {
    rel.split(' ').any(|token| token.trim().eq_ignore_ascii_case("canonical"))
}

/// Scans `h` for JSON-LD blocks, canonical links and Open Graph tags, in document order.
pub fn scan(h: &str) -> Page {
    let b = h.as_bytes();
    let n = b.len();
    let mut page = Page::default();
    let mut i = 0;
    let mut line = 1;
    let mut line_at = 0;
    while i < n {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"<!--") {
            let close = h[i + 4..].find("-->").map_or(n, |c| c + i + 4);
            i = (close + 3).min(n);
            continue;
        }
        if i + 1 >= n || !is_name_byte(b[i + 1]) {
            // `</x>`, `<!DOCTYPE>`, `<?xml?>` and a bare `<` carry nothing sdcheck reads.
            i += 1;
            continue;
        }
        let tag = read_tag(h, i + 1);
        i = tag.end;
        match tag.name.as_str() {
            "script" | "style" => {
                let close_tag: &[u8] = if tag.name == "script" { b"</script" } else { b"</style" };
                let close = find_ci(b, close_tag, i);
                if tag.name == "script" && is_json_ld_type(tag.attr("type").unwrap_or("")) {
                    line += b[line_at..i].iter().filter(|&&c| c == b'\n').count();
                    line_at = i;
                    page.scripts.push(Script { line, text: h[i..close].to_string() });
                }
                i = close;
            }
            "link" => {
                if has_canonical_rel(tag.attr("rel").unwrap_or("")) {
                    page.canonicals.push(tag.attr("href").unwrap_or("").trim().to_string());
                }
            }
            "meta" => {
                let key = tag.attr("property").or_else(|| tag.attr("name")).unwrap_or("");
                let key = key.trim().to_ascii_lowercase();
                if key.starts_with("og:") {
                    let content = tag.attr("content").unwrap_or("").trim().to_string();
                    page.og.push(Meta { key, content });
                }
            }
            _ => {}
        }
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(key: &str, content: &str) -> Meta {
        Meta { key: key.into(), content: content.into() }
    }

    #[test]
    fn scan_finds_every_json_ld_block_with_its_starting_line() {
        let h = "<html>\n<head>\n<script type=\"application/ld+json\">{\"a\":1}</script>\n<script>var x = '<script type=\"application/ld+json\">';</script>\n<SCRIPT TYPE='Application/LD+JSON; charset=utf-8'>\n{\"b\":2}\n</Script>\n</head></html>";
        let page = scan(h);
        assert_eq!(
            page.scripts,
            vec![Script { line: 3, text: "{\"a\":1}".into() }, Script { line: 5, text: "\n{\"b\":2}\n".into() },]
        );
    }

    #[test]
    fn scan_skips_json_ld_inside_comments() {
        let page = scan("<!-- <script type=\"application/ld+json\">{}</script> --><p>hi</p>");
        assert!(page.scripts.is_empty());
    }

    #[test]
    fn scan_reads_canonical_links_and_open_graph_tags_with_any_quoting() {
        let h = "<link rel=\"alternate canonical\" href=\" https://example.com/a?x=1&amp;y=2 \"><link rel=stylesheet href=/s.css><meta property='og:title' content='Tom &amp; Jerry'><meta name=\"OG:Image\" content=https://example.com/i.png /><meta name=\"description\" content=\"x\">";
        let page = scan(h);
        assert_eq!(page.canonicals, vec!["https://example.com/a?x=1&y=2"]);
        assert_eq!(page.og, vec![meta("og:title", "Tom & Jerry"), meta("og:image", "https://example.com/i.png")]);
    }

    #[test]
    fn scan_survives_truncated_markup() {
        let page = scan("<script type=\"application/ld+json\">{\"a\":");
        assert_eq!(page.scripts, vec![Script { line: 1, text: "{\"a\":".into() }]);
        assert_eq!(scan("<meta property=\"og:title").og, vec![meta("og:title", "")]);
        assert!(scan("<").scripts.is_empty());
        assert!(scan("<a = = >").scripts.is_empty());
        assert!(scan("<!-- never closed <script type=application/ld+json>{}").scripts.is_empty());
    }

    #[test]
    fn scan_keeps_line_numbers_across_non_ascii_text() {
        let page = scan("<p>héllo — ✓</p>\n\n<script type=application/ld+json>{}</script>");
        assert_eq!(page.scripts[0].line, 3);
    }

    #[test]
    fn attributes_decode_named_numeric_and_legacy_references() {
        assert_eq!(decode_attribute("a&amp;b &lt;&gt; &quot;q&quot; &apos;"), "a&b <> \"q\" '");
        assert_eq!(decode_attribute("&#169; &#xA9; &#X41 &#128; &#0; &#xD800;"), "© © A € \u{FFFD} \u{FFFD}");
        assert_eq!(decode_attribute("&NotSubset; &hellip; &unknown; & &#; &"), "⊂\u{20d2} … &unknown; & &#; &");
        // Legacy names without `;` decode, except before `=` or a letter or digit.
        assert_eq!(
            decode_attribute("&copy 2026 &amp &notit; &notin; ?a=1&copy=2&ampx"),
            "© 2026 & &notit; ∉ ?a=1&copy=2&ampx"
        );
    }
}
