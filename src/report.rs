//! Builds the report for one page and renders it as text or JSON.

use crate::check::{check_block, Block, Finding, Level};
use crate::json::Value;
use crate::page::{scan, Meta, Page};

/// The Open Graph properties sdcheck expects on a page that has any Open Graph tags.
pub const BASIC_OPEN_GRAPH: [&str; 4] = ["og:title", "og:type", "og:image", "og:url"];

/// Everything sdcheck found on one page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The file path or URL that was checked.
    pub source: String,
    /// `true` when the page has JSON-LD and no errors.
    pub ok: bool,
    pub errors: usize,
    pub warnings: usize,
    pub blocks: Vec<Block>,
    /// Findings about the page as a whole: missing JSON-LD, canonical links, Open Graph.
    pub page: Vec<Finding>,
    pub canonical: Vec<String>,
    pub open_graph: Vec<Meta>,
}

fn page_findings(page: &Page) -> Vec<Finding> {
    let mut out = vec![];
    if page.scripts.is_empty() {
        out.push(Finding::new(
            Level::Error,
            "no JSON-LD found: the page has no <script type=\"application/ld+json\"> block",
        ));
    }
    match page.canonicals.len() {
        0 => out.push(Finding::new(Level::Info, "no canonical link")),
        1 => {}
        n => out.push(Finding::new(Level::Warning, format!("{n} canonical links; a page should have one"))),
    }
    for c in &page.canonicals {
        if c.is_empty() {
            out.push(Finding::new(Level::Warning, "a canonical link has an empty href"));
        }
    }
    if page.og.is_empty() {
        out.push(Finding::new(Level::Info, "no Open Graph tags"));
    } else {
        let missing: Vec<&str> = BASIC_OPEN_GRAPH
            .into_iter()
            .filter(|key| !page.og.iter().any(|m| m.key == *key && !m.content.is_empty()))
            .collect();
        if !missing.is_empty() {
            out.push(Finding::new(Level::Info, format!("Open Graph is missing {}", missing.join(", "))));
        }
    }
    out
}

/// Checks the page `h`, read from `source`.
pub fn analyze(source: &str, h: &str) -> Report {
    let page = scan(h);
    let blocks: Vec<Block> =
        page.scripts.iter().enumerate().map(|(i, s)| check_block(i + 1, s.line, &s.text)).collect();
    let notes = page_findings(&page);
    let all = notes
        .iter()
        .chain(blocks.iter().flat_map(|b| b.findings.iter().chain(b.entities.iter().flat_map(|e| &e.findings))));
    let (mut errors, mut warnings) = (0, 0);
    for f in all {
        match f.level {
            Level::Error => errors += 1,
            Level::Warning => warnings += 1,
            Level::Info => {}
        }
    }
    Report {
        source: source.to_string(),
        ok: errors == 0 && !blocks.is_empty(),
        errors,
        warnings,
        blocks,
        page: notes,
        canonical: page.canonicals,
        open_graph: page.og,
    }
}

fn push_findings(out: &mut String, fs: &[Finding], indent: &str) {
    for f in fs {
        out.push_str(&format!("{indent}{:<7}  {}\n", f.level.as_str(), f.message));
    }
}

/// `s` followed by spaces up to `width` bytes, and at least one space.
fn pad(s: &str, width: usize) -> String {
    format!("{s}{}", " ".repeat(width.saturating_sub(s.len()).max(1)))
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn findings_value(fs: &[Finding]) -> Value {
    Value::Array(
        fs.iter()
            .map(|f| {
                Value::Object(vec![
                    ("level".into(), f.level.as_str().into()),
                    ("message".into(), f.message.as_str().into()),
                ])
            })
            .collect(),
    )
}

fn strings_value(items: &[String]) -> Value {
    Value::Array(items.iter().map(|s| s.as_str().into()).collect())
}

impl Report {
    /// The process exit status: 0 when the page passed, 1 when structured data is missing or
    /// invalid.
    pub fn exit_code(&self) -> u8 {
        if self.ok {
            0
        } else {
            1
        }
    }

    /// The report as a readable text.
    pub fn text(&self) -> String {
        let mut out = format!("sdcheck: {}\n", self.source);
        let mut entities = 0;
        for b in &self.blocks {
            out.push_str(&format!("\nJSON-LD block {} (line {})\n", b.index, b.line));
            push_findings(&mut out, &b.findings, "  ");
            for e in &b.entities {
                entities += 1;
                let types = if e.types.is_empty() { "(no @type)".to_string() } else { e.types.join(", ") };
                let at = if e.path.is_empty() { String::new() } else { format!(" at {}", e.path) };
                let status = if e.findings.is_empty() { ": ok" } else { "" };
                out.push_str(&format!("  {types}{at}{status}\n"));
                push_findings(&mut out, &e.findings, "    ");
            }
        }
        out.push_str("\nPage\n");
        for c in &self.canonical {
            out.push_str(&format!("  {}{c}\n", pad("canonical", 16)));
        }
        for m in &self.open_graph {
            out.push_str(&format!("  {}{}\n", pad(&m.key, 16), m.content));
        }
        push_findings(&mut out, &self.page, "  ");
        out.push_str(&format!(
            "\n{}: {}, {}, {}, {}\n",
            if self.ok { "PASS" } else { "FAIL" },
            plural(self.blocks.len(), "JSON-LD block", "JSON-LD blocks"),
            plural(entities, "entity", "entities"),
            plural(self.errors, "error", "errors"),
            plural(self.warnings, "warning", "warnings"),
        ));
        out
    }

    /// The report as a JSON value, with fields in the order `--json` prints them.
    pub fn to_value(&self) -> Value {
        let blocks = self
            .blocks
            .iter()
            .map(|b| {
                let entities = b
                    .entities
                    .iter()
                    .map(|e| {
                        Value::Object(vec![
                            ("path".into(), e.path.as_str().into()),
                            ("types".into(), strings_value(&e.types)),
                            ("findings".into(), findings_value(&e.findings)),
                        ])
                    })
                    .collect();
                Value::Object(vec![
                    ("index".into(), (b.index as u64).into()),
                    ("line".into(), (b.line as u64).into()),
                    ("valid_json".into(), b.valid_json.into()),
                    ("findings".into(), findings_value(&b.findings)),
                    ("entities".into(), Value::Array(entities)),
                ])
            })
            .collect();
        let open_graph = self
            .open_graph
            .iter()
            .map(|m| {
                Value::Object(vec![
                    ("key".into(), m.key.as_str().into()),
                    ("content".into(), m.content.as_str().into()),
                ])
            })
            .collect();
        Value::Object(vec![
            ("source".into(), self.source.as_str().into()),
            ("ok".into(), self.ok.into()),
            ("errors".into(), (self.errors as u64).into()),
            ("warnings".into(), (self.warnings as u64).into()),
            ("blocks".into(), Value::Array(blocks)),
            ("page".into(), findings_value(&self.page)),
            ("canonical".into(), strings_value(&self.canonical)),
            ("open_graph".into(), Value::Array(open_graph)),
        ])
    }

    /// The report as pretty-printed JSON, ending in a newline.
    pub fn json(&self) -> String {
        let mut out = self.to_value().encode_pretty();
        out.push('\n');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Report {
        let path = format!("fixtures/{name}");
        let text = std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        analyze(&path, &text)
    }

    fn lines_with<'a>(text: &'a str, needle: &str) -> Vec<&'a str> {
        text.lines().filter(|l| l.contains(needle)).map(str::trim).collect()
    }

    fn warning(m: &str) -> Finding {
        Finding::new(Level::Warning, m)
    }

    #[test]
    fn a_complete_article_page_passes() {
        let r = fixture("article.html");
        assert!(r.ok);
        assert_eq!(r.exit_code(), 0);
        assert_eq!((r.errors, r.warnings), (0, 0));
        assert_eq!(r.blocks.len(), 2);
        assert_eq!(r.blocks[0].line, 11);
        assert_eq!(r.canonical, vec!["https://example.test/blog/checker"]);
        assert_eq!(r.open_graph.len(), 4);
        assert!(r.page.is_empty());
        assert!(r.text().ends_with("\nPASS: 2 JSON-LD blocks, 2 entities, 0 errors, 0 warnings\n"));
    }

    #[test]
    fn a_graph_page_passes_with_warnings_for_its_organization() {
        let r = fixture("graph.html");
        assert!(r.ok);
        assert_eq!((r.errors, r.warnings), (0, 2));
        assert_eq!(r.blocks.len(), 1);
        assert_eq!(r.blocks[0].line, 7);
        let e = &r.blocks[0].entities;
        assert_eq!(e.len(), 4);
        assert_eq!(e[0].path, "@graph[0]");
        assert_eq!(e[0].types, vec!["WebSite"]);
        assert!(e[0].findings.is_empty());
        assert_eq!(
            e[1].findings,
            vec![
                warning("Organization: missing recommended \"logo\""),
                warning("Organization: missing recommended \"sameAs\"")
            ]
        );
        assert_eq!(e[2].types, vec!["BreadcrumbList"]);
        assert!(e[2].findings.is_empty());
        assert_eq!(e[3].types, vec!["FAQPage"]);
        assert!(e[3].findings.is_empty());
        assert_eq!(r.page, vec![Finding::new(Level::Info, "Open Graph is missing og:type, og:image, og:url")]);
    }

    #[test]
    fn missing_required_fields_fail_the_page() {
        let r = fixture("missing-fields.html");
        assert!(!r.ok);
        assert_eq!(r.exit_code(), 1);
        assert_eq!((r.errors, r.warnings), (2, 9));
        let text = r.text();
        assert_eq!(
            lines_with(&text, "error    "),
            vec![
                "error    Product offers[0]: missing required one of \"priceCurrency\", \"priceSpecification\"",
                "error    LocalBusiness: missing required \"address\"",
            ]
        );
        assert!(text.contains("\nFAIL: 2 JSON-LD blocks, 2 entities, 2 errors, 9 warnings\n"));
    }

    #[test]
    fn the_text_report_matches_the_readme_example() {
        let want = r#"sdcheck: fixtures/missing-fields.html

JSON-LD block 1 (line 5)
  Product
    warning  Product: missing recommended "description"
    warning  Product: missing recommended "brand"
    warning  Product: missing recommended one of "sku", "gtin", "gtin8", "gtin12", "gtin13", "gtin14", "mpn"
    error    Product offers[0]: missing required one of "priceCurrency", "priceSpecification"
    warning  Product offers[0]: missing recommended "availability"

JSON-LD block 2 (line 14)
  LocalBusiness
    error    LocalBusiness: missing required "address"
    warning  LocalBusiness: missing recommended "url"
    warning  LocalBusiness: missing recommended "image"
    warning  LocalBusiness: missing recommended "geo"
    warning  LocalBusiness: missing recommended one of "openingHoursSpecification", "openingHours"
    warning  LocalBusiness: missing recommended "priceRange"

Page
  info     no canonical link
  info     no Open Graph tags

FAIL: 2 JSON-LD blocks, 2 entities, 2 errors, 9 warnings
"#;
        assert_eq!(fixture("missing-fields.html").text(), want);
    }

    #[test]
    fn the_text_report_lists_canonical_and_open_graph_and_entity_paths() {
        let text = fixture("graph.html").text();
        assert!(text.contains("\n  WebSite at @graph[0]: ok\n"));
        assert!(
            text.contains("\n  Organization at @graph[1]\n    warning  Organization: missing recommended \"logo\"\n")
        );
        assert!(text.contains("\nPage\n  canonical       https://acme.test/help\n  og:title        Acme Help Center\n  info     Open Graph is missing og:type, og:image, og:url\n"));
        let text = fixture("bad-context.html").text();
        assert!(text.contains("\n  (no @type)\n    error    missing @type\n"));
        assert_eq!(pad("og:image:secure_url", 16), "og:image:secure_url ");
    }

    #[test]
    fn invalid_json_in_one_block_fails_the_page_and_names_the_line() {
        let r = fixture("invalid-json.html");
        assert!(!r.ok);
        assert_eq!(r.errors, 1);
        assert!(!r.blocks[0].valid_json);
        assert!(r.blocks[1].valid_json);
        assert_eq!(
            r.blocks[0].findings,
            vec![Finding::new(Level::Error, "invalid JSON at line 11, column 1: expected a quoted string")]
        );
        assert_eq!(r.blocks[1].entities[0].types, vec!["Organization"]);
    }

    #[test]
    fn a_wrong_context_and_a_missing_type_are_errors() {
        let r = fixture("bad-context.html");
        assert_eq!(r.errors, 3);
        assert_eq!(
            r.blocks[0].findings,
            vec![Finding::new(
                Level::Error,
                "unexpected @context \"https://schema.example/\": expected \"https://schema.org\""
            )]
        );
        assert!(r.blocks[0].entities[0].findings.is_empty());
        assert_eq!(r.blocks[1].findings, vec![Finding::new(Level::Error, "missing @context")]);
        assert_eq!(r.blocks[1].entities[0].findings, vec![Finding::new(Level::Error, "missing @type")]);
    }

    #[test]
    fn a_page_without_json_ld_fails_and_still_reports_canonical_and_open_graph() {
        let r = fixture("no-jsonld.html");
        assert!(!r.ok);
        assert!(r.blocks.is_empty());
        assert_eq!((r.errors, r.warnings), (1, 1));
        assert_eq!(r.canonical, vec!["https://plain.test/a", "https://plain.test/b"]);
        assert_eq!(
            r.page,
            vec![
                Finding::new(
                    Level::Error,
                    "no JSON-LD found: the page has no <script type=\"application/ld+json\"> block"
                ),
                warning("2 canonical links; a page should have one"),
                Finding::new(Level::Info, "Open Graph is missing og:type, og:image, og:url"),
            ]
        );
    }

    #[test]
    fn an_empty_canonical_href_is_a_warning() {
        let r = analyze("x", "<link rel=canonical href=''><script type=application/ld+json>{\"@context\":\"https://schema.org\",\"@type\":\"Person\"}</script>");
        assert!(r.ok);
        assert_eq!(
            r.page,
            vec![warning("a canonical link has an empty href"), Finding::new(Level::Info, "no Open Graph tags")]
        );
    }

    #[test]
    fn the_json_report_parses_back_to_the_same_report() {
        let r = fixture("missing-fields.html");
        let json = r.json();
        assert!(json.ends_with("}\n"));
        let v = Value::parse(&json).unwrap();
        assert_eq!(v, r.to_value());
        assert_eq!(v.get("ok"), Some(&Value::Bool(false)));
        assert_eq!(v.get("errors"), Some(&Value::Number("2".into())));
        assert_eq!(v.get("source").and_then(Value::as_str), Some("fixtures/missing-fields.html"));
        let block = &v.get("blocks").and_then(Value::as_array).unwrap()[0];
        assert_eq!(block.get("line"), Some(&Value::Number("5".into())));
        let entity = &block.get("entities").and_then(Value::as_array).unwrap()[0];
        assert_eq!(entity.get("types").and_then(Value::as_array).unwrap()[0].as_str(), Some("Product"));
        let finding = &entity.get("findings").and_then(Value::as_array).unwrap()[0];
        assert_eq!(finding.get("level").and_then(Value::as_str), Some("warning"));
        let keys: Vec<&str> = match &v {
            Value::Object(pairs) => pairs.iter().map(|(k, _)| k.as_str()).collect(),
            _ => vec![],
        };
        assert_eq!(keys, vec!["source", "ok", "errors", "warnings", "blocks", "page", "canonical", "open_graph"]);
    }
}
