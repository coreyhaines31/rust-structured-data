//! Checks JSON-LD blocks: JSON syntax, `@context`, `@type`, and the common required and
//! recommended fields for eight schema.org types. This is not full schema.org validation: it
//! never checks value types, enumerations, or properties outside the lists in [`rule`].

use crate::json::Value;

/// How serious a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
    Info,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warning => "warning",
            Level::Info => "info",
        }
    }
}

/// One problem or note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub level: Level,
    pub message: String,
}

impl Finding {
    pub fn new(level: Level, message: impl Into<String>) -> Finding {
        Finding { level, message: message.into() }
    }
}

/// One top-level entity in a block: the block's root object, an item of a root array, or an
/// item of `@graph`. `path` locates it inside the block, such as `@graph[1]` (empty for the root).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entity {
    pub path: String,
    pub types: Vec<String>,
    pub findings: Vec<Finding>,
}

/// One JSON-LD block and what was found in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub index: usize,
    pub line: usize,
    pub valid_json: bool,
    pub findings: Vec<Finding>,
    pub entities: Vec<Entity>,
}

/// The fields sdcheck checks on one type. Each entry names one field, or alternatives joined
/// by `|`, any one of which is enough.
struct Rule {
    required: &'static [&'static str],
    recommended: &'static [&'static str],
}

fn rule(t: &str) -> Option<Rule> {
    let (required, recommended): (&[&str], &[&str]) = match t {
        "Article" | "BlogPosting" => {
            (&["headline"], &["image", "author", "datePublished", "dateModified", "publisher"])
        }
        "Product" => (
            &["name", "offers|review|aggregateRating"],
            &["image", "description", "brand", "sku|gtin|gtin8|gtin12|gtin13|gtin14|mpn"],
        ),
        "Organization" => (&["name"], &["url", "logo", "sameAs"]),
        "WebSite" => (&["name", "url"], &[]),
        "FAQPage" => (&["mainEntity"], &[]),
        "BreadcrumbList" => (&["itemListElement"], &[]),
        "LocalBusiness" => (
            &["name", "address"],
            &["telephone", "url", "image", "geo", "openingHoursSpecification|openingHours", "priceRange"],
        ),
        _ => return None,
    };
    Some(Rule { required, recommended })
}

/// Adds a finding unless the same one is already there.
fn add(out: &mut Vec<Finding>, level: Level, message: String) {
    if !out.iter().any(|f| f.level == level && f.message == message) {
        out.push(Finding { level, message });
    }
}

/// Whether `v` holds a usable value: not null, and not an empty string, list or object.
fn is_filled(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Str(s) => !s.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(pairs) => !pairs.is_empty(),
        Value::Bool(_) | Value::Number(_) => true,
    }
}

fn has_field(node: &Value, name: &str) -> bool {
    node.get(name).is_some_and(is_filled)
}

/// Whether `node` has `spec`: one field name, or alternatives joined by `|`.
fn has_any(node: &Value, spec: &str) -> bool {
    spec.split('|').any(|name| has_field(node, name))
}

fn describe(spec: &str) -> String {
    let quoted: Vec<String> = spec.split('|').map(|name| format!("\"{name}\"")).collect();
    if quoted.len() == 1 {
        quoted[0].clone()
    } else {
        format!("one of {}", quoted.join(", "))
    }
}

fn need(node: &Value, spec: &str, what: &str, level: Level, out: &mut Vec<Finding>) {
    if !has_any(node, spec) {
        let kind = if level == Level::Error { "required" } else { "recommended" };
        add(out, level, format!("{what}: missing {kind} {}", describe(spec)));
    }
}

/// `@type` names with a schema.org prefix removed: `https://schema.org/Product` is `Product`.
fn short_type(t: &str) -> String {
    let s = t.trim();
    ["https://schema.org/", "http://schema.org/", "schema:"]
        .iter()
        .find_map(|prefix| s.strip_prefix(prefix))
        .unwrap_or(s)
        .to_string()
}

/// The `@type` names of `node`, or `None` when `@type` is not a string or list of strings.
fn types_of(node: &Value) -> Option<Vec<String>> {
    match node.get("@type") {
        None => Some(vec![]),
        Some(Value::Str(s)) if s.trim().is_empty() => Some(vec![]),
        Some(Value::Str(s)) => Some(vec![short_type(s)]),
        Some(Value::Array(items)) => {
            let mut names = vec![];
            for item in items {
                let s = item.as_str()?;
                if !s.trim().is_empty() {
                    names.push(short_type(s));
                }
            }
            Some(names)
        }
        Some(_) => None,
    }
}

fn has_type(node: &Value, want: &str) -> bool {
    types_of(node).unwrap_or_default().iter().any(|t| t == want)
}

/// The items of a field that may be one object or a list of them.
fn items_of<'a>(node: &'a Value, name: &str) -> Vec<&'a Value> {
    match node.get(name) {
        None => vec![],
        Some(Value::Array(items)) => items.iter().collect(),
        Some(v) => vec![v],
    }
}

fn check_offers(node: &Value, out: &mut Vec<Finding>) {
    for (i, offer) in items_of(node, "offers").into_iter().enumerate() {
        let what = format!("Product offers[{i}]");
        if !offer.is_object() {
            add(out, Level::Error, format!("{what}: expected an Offer object"));
            continue;
        }
        need(offer, "price|lowPrice|priceSpecification", &what, Level::Error, out);
        need(offer, "priceCurrency|priceSpecification", &what, Level::Error, out);
        need(offer, "availability", &what, Level::Warning, out);
    }
}

fn check_faq(node: &Value, out: &mut Vec<Finding>) {
    for (i, q) in items_of(node, "mainEntity").into_iter().enumerate() {
        let what = format!("FAQPage mainEntity[{i}]");
        if !q.is_object() || !has_type(q, "Question") {
            add(out, Level::Error, format!("{what}: expected an object with \"@type\": \"Question\""));
            continue;
        }
        need(q, "name", &what, Level::Error, out);
        need(q, "acceptedAnswer", &what, Level::Error, out);
        for answer in items_of(q, "acceptedAnswer") {
            if answer.is_object() {
                need(answer, "text", &format!("{what} acceptedAnswer"), Level::Error, out);
            } else {
                add(out, Level::Error, format!("{what}: acceptedAnswer should be an Answer object with \"text\""));
            }
        }
    }
}

fn check_breadcrumbs(node: &Value, out: &mut Vec<Finding>) {
    let items = items_of(node, "itemListElement");
    for (i, it) in items.iter().enumerate() {
        let what = format!("BreadcrumbList itemListElement[{i}]");
        if !it.is_object() {
            add(out, Level::Error, format!("{what}: expected a ListItem object"));
            continue;
        }
        need(it, "position", &what, Level::Error, out);
        let named = has_field(it, "name") || it.get("item").is_some_and(|t| t.is_object() && has_field(t, "name"));
        if !named {
            add(out, Level::Error, format!("{what}: missing required \"name\""));
        }
        // The last crumb may leave out `item`: it is the current page.
        if i + 1 < items.len() {
            need(it, "item", &what, Level::Error, out);
        }
    }
}

/// Checks the fields of one entity that has the type `t`, or returns false when sdcheck has
/// no rules for `t`.
fn check_fields(node: &Value, t: &str, out: &mut Vec<Finding>) -> bool {
    let Some(r) = rule(t) else { return false };
    for spec in r.required {
        need(node, spec, t, Level::Error, out);
    }
    for spec in r.recommended {
        need(node, spec, t, Level::Warning, out);
    }
    match t {
        "Product" => check_offers(node, out),
        "FAQPage" => check_faq(node, out),
        "BreadcrumbList" => check_breadcrumbs(node, out),
        _ => {}
    }
    true
}

/// `None` when `ctx` names schema.org, otherwise what is wrong with it.
fn context_problem(ctx: &Value) -> Option<String> {
    match ctx {
        Value::Str(s) => {
            let url = s.trim().to_ascii_lowercase();
            let bare = url.strip_suffix('/').unwrap_or(&url);
            if bare == "https://schema.org" || bare == "http://schema.org" {
                None
            } else {
                Some(format!("unexpected @context \"{}\": expected \"https://schema.org\"", s.trim()))
            }
        }
        Value::Array(items) => {
            if items.iter().any(|item| context_problem(item).is_none()) {
                None
            } else {
                Some("unexpected @context: none of its entries is \"https://schema.org\"".to_string())
            }
        }
        Value::Object(_) => {
            if ctx.get("@vocab").is_some_and(|vocab| context_problem(vocab).is_none()) {
                None
            } else {
                Some("unexpected @context object: expected \"@vocab\": \"https://schema.org\"".to_string())
            }
        }
        _ => Some(format!("unexpected @context {}: expected \"https://schema.org\"", ctx.encode())),
    }
}

/// `"path: "`, or nothing for the block's root.
fn where_prefix(path: &str) -> String {
    if path.is_empty() {
        String::new()
    } else {
        format!("{path}: ")
    }
}

fn check_entity(node: &Value, path: &str) -> Entity {
    let mut findings = vec![];
    let at = where_prefix(path);
    if !node.is_object() {
        add(&mut findings, Level::Error, format!("{at}expected a JSON object"));
        return Entity { path: path.to_string(), types: vec![], findings };
    }
    let types = match types_of(node) {
        Some(names) => {
            if names.is_empty() {
                add(&mut findings, Level::Error, format!("{at}missing @type"));
            }
            names
        }
        None => {
            add(&mut findings, Level::Error, format!("{at}@type must be a string or a list of strings"));
            vec![]
        }
    };
    for t in &types {
        if !check_fields(node, t, &mut findings) {
            let note = format!("{t} is not a type sdcheck has field rules for; only @context and @type were checked");
            add(&mut findings, Level::Info, note);
        }
    }
    Entity { path: path.to_string(), types, findings }
}

/// Checks one top-level object: a node, or a `@graph` container. `inherited` says whether an
/// enclosing object already set a `@context`.
fn check_top(node: &Value, path: &str, inherited: bool, block: &mut Block) {
    if !node.is_object() {
        block.entities.push(check_entity(node, path));
        return;
    }
    let at = where_prefix(path);
    let mut has_context = inherited;
    if let Some(ctx) = node.get("@context") {
        if let Some(problem) = context_problem(ctx) {
            add(&mut block.findings, Level::Error, format!("{at}{problem}"));
        }
        has_context = true;
    }
    if !has_context {
        add(&mut block.findings, Level::Error, format!("{at}missing @context"));
    }
    let Some(graph) = node.get("@graph") else {
        block.entities.push(check_entity(node, path));
        return;
    };
    let prefix = if path.is_empty() { "@graph".to_string() } else { format!("{path}.@graph") };
    match graph {
        Value::Array(items) => {
            if items.is_empty() {
                add(&mut block.findings, Level::Error, format!("{prefix} is empty"));
            }
            for (i, item) in items.iter().enumerate() {
                check_top(item, &format!("{prefix}[{i}]"), true, block);
            }
        }
        _ => check_top(graph, &prefix, true, block),
    }
    // A `@graph` container may also describe a node of its own.
    if node.get("@type").is_some() {
        block.entities.push(check_entity(node, path));
    }
}

/// Checks one JSON-LD block. `index` counts blocks from 1 and `line` is where the block starts
/// in the page, so JSON syntax errors can name a page line.
pub fn check_block(index: usize, line: usize, text: &str) -> Block {
    let mut block = Block { index, line, valid_json: false, findings: vec![], entities: vec![] };
    if text.trim().is_empty() {
        add(&mut block.findings, Level::Error, "empty JSON-LD block".to_string());
        return block;
    }
    let root = match Value::parse(text) {
        Ok(root) => root,
        Err(bad) => {
            let (at_line, column) = bad.location(text);
            let expected = if bad.expected == "str" { "a quoted string" } else { bad.expected };
            let message = format!("invalid JSON at line {}, column {column}: expected {expected}", line + at_line - 1);
            add(&mut block.findings, Level::Error, message);
            return block;
        }
    };
    block.valid_json = true;
    match &root {
        Value::Array(items) => {
            if items.is_empty() {
                add(&mut block.findings, Level::Error, "JSON-LD block is an empty list".to_string());
            }
            for (i, item) in items.iter().enumerate() {
                check_top(item, &format!("[{i}]"), false, &mut block);
            }
        }
        Value::Object(_) => check_top(&root, "", false, &mut block),
        _ => add(&mut block.findings, Level::Error, "JSON-LD block must be an object or a list of objects".to_string()),
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(fs: &[Finding], level: Level) -> Vec<&str> {
        fs.iter().filter(|f| f.level == level).map(|f| f.message.as_str()).collect()
    }

    fn all_messages(b: &Block) -> Vec<String> {
        b.findings
            .iter()
            .chain(b.entities.iter().flat_map(|e| &e.findings))
            .map(|f| format!("{}: {}", f.level.as_str(), f.message))
            .collect()
    }

    fn check(text: &str) -> Vec<String> {
        all_messages(&check_block(1, 1, text))
    }

    #[test]
    fn a_complete_organization_has_no_findings() {
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@type": "Organization", "name": "Acme", "url": "https://acme.test", "logo": "https://acme.test/l.png", "sameAs": ["https://x.test/acme"]}"#,
        );
        assert!(b.valid_json);
        assert!(b.findings.is_empty());
        assert_eq!(b.entities.len(), 1);
        assert_eq!(b.entities[0].types, vec!["Organization"]);
        assert!(b.entities[0].findings.is_empty());
    }

    #[test]
    fn invalid_json_names_the_page_line_and_column() {
        let b = check_block(1, 10, "{\n  \"@type\": \"Thing\",,\n}");
        assert!(!b.valid_json);
        assert!(b.entities.is_empty());
        assert_eq!(all_messages(&b), vec!["error: invalid JSON at line 11, column 20: expected a quoted string"]);
        assert_eq!(check("{\"a\" 1}"), vec!["error: invalid JSON at line 1, column 6: expected `:`"]);
    }

    #[test]
    fn empty_blocks_and_non_object_roots_are_errors() {
        assert_eq!(check("  \n "), vec!["error: empty JSON-LD block"]);
        assert_eq!(check("\"hi\""), vec!["error: JSON-LD block must be an object or a list of objects"]);
        assert_eq!(check("[]"), vec!["error: JSON-LD block is an empty list"]);
        assert_eq!(check("[\"x\"]"), vec!["error: [0]: expected a JSON object"]);
    }

    #[test]
    fn context_must_name_schema_org() {
        let org = r#""@type": "Organization", "name": "A", "url": "u", "logo": "l", "sameAs": "s""#;
        assert_eq!(check(&format!("{{{org}}}")), vec!["error: missing @context"]);
        assert_eq!(
            check(&format!("{{\"@context\": \"https://example.com/\", {org}}}")),
            vec!["error: unexpected @context \"https://example.com/\": expected \"https://schema.org\""]
        );
        assert!(check(&format!("{{\"@context\": \"http://Schema.org/\", {org}}}")).is_empty());
        assert!(check(&format!("{{\"@context\": [\"https://schema.org\", {{\"x\": \"y\"}}], {org}}}")).is_empty());
        assert!(check(&format!("{{\"@context\": {{\"@vocab\": \"https://schema.org/\"}}, {org}}}")).is_empty());
        assert_eq!(
            check(&format!("{{\"@context\": 5, {org}}}")),
            vec!["error: unexpected @context 5: expected \"https://schema.org\""]
        );
        assert_eq!(
            check(&format!("{{\"@context\": [\"https://a.test\"], {org}}}")),
            vec!["error: unexpected @context: none of its entries is \"https://schema.org\""]
        );
        assert_eq!(
            check(&format!("{{\"@context\": {{\"@vocab\": \"https://a.test\"}}, {org}}}")),
            vec!["error: unexpected @context object: expected \"@vocab\": \"https://schema.org\""]
        );
    }

    #[test]
    fn type_must_be_present_and_be_text() {
        let ctx = r#""@context": "https://schema.org""#;
        assert_eq!(check(&format!("{{{ctx}, \"name\": \"A\"}}")), vec!["error: missing @type"]);
        assert_eq!(check(&format!("{{{ctx}, \"@type\": \"\"}}")), vec!["error: missing @type"]);
        assert_eq!(
            check(&format!("{{{ctx}, \"@type\": 3}}")),
            vec!["error: @type must be a string or a list of strings"]
        );
        assert_eq!(
            check(&format!("{{{ctx}, \"@type\": [\"Thing\", 3]}}")),
            vec!["error: @type must be a string or a list of strings"]
        );
    }

    #[test]
    fn graph_items_inherit_context_and_are_checked_one_by_one() {
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@graph": [
                {"@type": "WebSite", "name": "Acme", "url": "https://acme.test"},
                {"@id": "urn:x:nothing"},
                {"@type": "Product", "name": "Kettle"}
            ]}"#,
        );
        assert!(b.findings.is_empty());
        assert_eq!(b.entities.len(), 3);
        assert_eq!(b.entities[0].path, "@graph[0]");
        assert!(b.entities[0].findings.is_empty());
        assert_eq!(messages(&b.entities[1].findings, Level::Error), vec!["@graph[1]: missing @type"]);
        assert_eq!(b.entities[2].path, "@graph[2]");
        assert_eq!(
            messages(&b.entities[2].findings, Level::Error),
            vec!["Product: missing required one of \"offers\", \"review\", \"aggregateRating\""]
        );
    }

    #[test]
    fn graph_edge_cases() {
        assert_eq!(check(r#"{"@context": "https://schema.org", "@graph": []}"#), vec!["error: @graph is empty"]);
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@type": "WebSite", "name": "A", "url": "u", "@graph": {"@type": "WebSite", "name": "B", "url": "v"}}"#,
        );
        assert!(all_messages(&b).is_empty());
        let paths: Vec<&str> = b.entities.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["@graph", ""]);
        assert_eq!(
            check(r#"[{"@graph": [{"@type": "WebSite", "name": "A", "url": "u"}]}]"#),
            vec!["error: [0]: missing @context"]
        );
    }

    #[test]
    fn a_root_list_needs_context_on_every_item() {
        let b = check_block(
            1,
            1,
            r#"[
                {"@context": "https://schema.org", "@type": "WebSite", "name": "A", "url": "u"},
                {"@type": "WebSite", "name": "B", "url": "v"}
            ]"#,
        );
        assert_eq!(all_messages(&b), vec!["error: [1]: missing @context"]);
        assert_eq!(b.entities[1].path, "[1]");
    }

    #[test]
    fn product_offers_need_a_price_and_a_currency() {
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@type": "Product", "name": "Kettle", "image": "k.png",
            "description": "Boils water", "brand": {"@type": "Brand", "name": "Acme"}, "gtin13": "0123456789012",
            "offers": [{"@type": "Offer", "price": "20.00", "priceCurrency": "USD", "availability": "https://schema.org/InStock"},
                       {"@type": "Offer", "price": 0}, "free"]}"#,
        );
        assert_eq!(
            all_messages(&b),
            vec![
                "error: Product offers[1]: missing required one of \"priceCurrency\", \"priceSpecification\"",
                "warning: Product offers[1]: missing recommended \"availability\"",
                "error: Product offers[2]: expected an Offer object",
            ]
        );
    }

    #[test]
    fn a_product_with_only_a_review_needs_no_offers() {
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@type": "Product", "name": "Kettle", "review": {"@type": "Review"}}"#,
        );
        assert!(messages(&b.entities[0].findings, Level::Error).is_empty());
        assert_eq!(messages(&b.entities[0].findings, Level::Warning).len(), 4);
    }

    #[test]
    fn article_and_blog_posting_need_a_headline_and_empty_values_count_as_missing() {
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@type": ["https://schema.org/BlogPosting", "Thing"], "headline": "  ", "author": [], "image": "a.png", "datePublished": "2026-01-02", "dateModified": "2026-01-03", "publisher": {"@type": "Organization", "name": "A"}}"#,
        );
        assert_eq!(b.entities[0].types, vec!["BlogPosting", "Thing"]);
        assert_eq!(
            all_messages(&b),
            vec![
                "error: BlogPosting: missing required \"headline\"",
                "warning: BlogPosting: missing recommended \"author\"",
                "info: Thing is not a type sdcheck has field rules for; only @context and @type were checked",
            ]
        );
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@type": "schema:Article", "headline": null, "image": {}}"#,
        );
        assert_eq!(b.entities[0].types, vec!["Article"]);
        assert_eq!(messages(&b.entities[0].findings, Level::Error), vec!["Article: missing required \"headline\""]);
        assert_eq!(messages(&b.entities[0].findings, Level::Warning).len(), 5);
    }

    #[test]
    fn faq_page_questions_need_a_name_and_an_answer_with_text() {
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@type": "FAQPage", "mainEntity": [
                {"@type": "Question", "name": "Why?", "acceptedAnswer": {"@type": "Answer", "text": "Because."}},
                {"@type": "Question", "name": "How?", "acceptedAnswer": {"@type": "Answer"}},
                {"@type": "Answer", "text": "stray"},
                {"@type": "Question", "name": "What?", "acceptedAnswer": "A string"}
            ]}"#,
        );
        assert_eq!(
            all_messages(&b),
            vec![
                "error: FAQPage mainEntity[1] acceptedAnswer: missing required \"text\"",
                "error: FAQPage mainEntity[2]: expected an object with \"@type\": \"Question\"",
                "error: FAQPage mainEntity[3]: acceptedAnswer should be an Answer object with \"text\"",
            ]
        );
    }

    #[test]
    fn breadcrumb_list_items_need_position_name_and_item_except_the_last_item() {
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@type": "BreadcrumbList", "itemListElement": [
                {"@type": "ListItem", "position": 1, "item": {"@id": "https://a.test/", "name": "Home"}},
                {"@type": "ListItem", "position": 2, "name": "Docs"},
                {"@type": "ListItem", "name": "Page"}
            ]}"#,
        );
        assert_eq!(
            all_messages(&b),
            vec![
                "error: BreadcrumbList itemListElement[1]: missing required \"item\"",
                "error: BreadcrumbList itemListElement[2]: missing required \"position\"",
            ]
        );
        assert_eq!(
            check(
                r#"{"@context": "https://schema.org", "@type": "BreadcrumbList", "itemListElement": [5, {"position": 2, "item": "u"}]}"#
            ),
            vec![
                "error: BreadcrumbList itemListElement[0]: expected a ListItem object",
                "error: BreadcrumbList itemListElement[1]: missing required \"name\"",
            ]
        );
    }

    #[test]
    fn local_business_needs_a_name_and_an_address() {
        let b = check_block(
            1,
            1,
            r#"{"@context": "https://schema.org", "@type": "LocalBusiness", "name": "Cafe", "telephone": "555", "url": "u", "image": "i", "geo": {"latitude": 1}, "openingHours": "Mo-Fr 09:00-17:00"}"#,
        );
        assert_eq!(
            all_messages(&b),
            vec![
                "error: LocalBusiness: missing required \"address\"",
                "warning: LocalBusiness: missing recommended \"priceRange\""
            ]
        );
    }
}
