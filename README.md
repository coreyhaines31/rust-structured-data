# rust-structured-data

`sdcheck` is a small command-line checker for the structured data on one web page. Give it a local HTML file or a URL and it finds the page's JSON-LD, checks it, and tells you what is broken or missing. It exits non-zero when structured data is missing or invalid, so it fits in a CI step or a pre-publish script.

This is the Rust version of [blood-structured-data](https://github.com/coreyhaines31/blood-structured-data). It has the same checks, messages, text and JSON output, and exit codes. There is also a Go version, [`go-structured-data`](https://github.com/coreyhaines31/go-structured-data).

It builds to one native binary. It has no accounts, no hosted service, no analytics and no telemetry. The only network request it makes is fetching the URL you give it.

## What it checks

`sdcheck` does not do full schema.org validation. It checks these things and nothing else:

- **JSON-LD blocks.** Every `<script type="application/ld+json">` on the page, including several blocks per page, a list of objects in one block, and `@graph`. Blocks inside HTML comments are ignored.
- **Valid JSON.** A block that does not parse is an error, with the page line and column of the problem.
- **`@context`.** Each top-level object needs a `@context` of `https://schema.org` (`http://`, a trailing slash, a list containing it, or an object with `"@vocab": "https://schema.org"` also pass). Missing or any other context is an error. Items in `@graph` inherit the container's context.
- **`@type`.** Each top-level object and each `@graph` item needs a `@type`, as a string or list of strings. `https://schema.org/Product` and `schema:Product` count as `Product`.
- **Common fields for eight types.** Missing required fields are errors and missing recommended fields are warnings. A field that is `null`, `""`, `[]` or `{}` counts as missing. "One of" means any one of the listed fields is enough.

| Type | Required | Recommended |
|---|---|---|
| Article, BlogPosting | `headline` | `image`, `author`, `datePublished`, `dateModified`, `publisher` |
| Product | `name`; one of `offers`, `review`, `aggregateRating` | `image`, `description`, `brand`; one of `sku`, `gtin`, `gtin8`, `gtin12`, `gtin13`, `gtin14`, `mpn` |
| Product `offers` (each) | one of `price`, `lowPrice`, `priceSpecification`; one of `priceCurrency`, `priceSpecification` | `availability` |
| Organization | `name` | `url`, `logo`, `sameAs` |
| WebSite | `name`, `url` | |
| FAQPage | `mainEntity`; each item is a `Question` with `name` and an `acceptedAnswer` that has `text` | |
| BreadcrumbList | `itemListElement`; each item has `position`, `name` (or `item.name`), and `item` (except the last item, the current page) | |
| LocalBusiness | `name`, `address` | `telephone`, `url`, `image`, `geo`, one of `openingHoursSpecification`, `openingHours`, `priceRange` |

These lists follow the fields Google's structured data guides ask for most often, simplified. They are this tool's own choice of what to check, not an official list, and search engines may want more or less.

Other types, such as `Person` or `Recipe`, pass the `@context` and `@type` checks and get an `info` note that their fields were not checked.

**Extra context, not checks.** The report also lists the page's canonical links and Open Graph tags. It warns about more than one canonical link, and notes when there is no canonical link, no Open Graph, or no `og:title`, `og:type`, `og:image` or `og:url`. These notes never fail the run.

## Build

You need Rust 1.85 or newer and a C compiler (`cc`), which the TLS library needs.

```sh
git clone https://github.com/coreyhaines31/rust-structured-data
cd rust-structured-data
cargo build --release
./target/release/sdcheck --version
```

Or install it into `~/.cargo/bin`:

```sh
cargo install --path .
```

### Dependencies

The checker itself uses only the Rust standard library: the HTML scanner, the JSON parser and encoder, and the HTML entity table are part of this crate. The one direct dependency is [`ureq`](https://crates.io/crates/ureq) 3, a small blocking HTTP client, for fetching URLs. It brings in [`rustls`](https://crates.io/crates/rustls) for HTTPS, using the aws-lc-rs crypto provider and the Mozilla root certificates from [`webpki-roots`](https://crates.io/crates/webpki-roots). `Cargo.lock` is committed. The tests use no extra crates.

## Run

```sh
sdcheck page.html
sdcheck https://example.com/blog/post
sdcheck --json https://example.com/ > report.json
sdcheck --help
```

A page with missing fields:

```text
$ sdcheck fixtures/missing-fields.html
sdcheck: fixtures/missing-fields.html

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
```

A page that passes, with a `@graph`:

```text
$ sdcheck fixtures/graph.html
sdcheck: fixtures/graph.html

JSON-LD block 1 (line 7)
  WebSite at @graph[0]: ok
  Organization at @graph[1]
    warning  Organization: missing recommended "logo"
    warning  Organization: missing recommended "sameAs"
  BreadcrumbList at @graph[2]: ok
  FAQPage at @graph[3]: ok

Page
  canonical       https://acme.test/help
  og:title        Acme Help Center
  info     Open Graph is missing og:type, og:image, og:url

PASS: 1 JSON-LD block, 4 entities, 0 errors, 2 warnings
```

Broken JSON names the line and column in the page:

```text
$ sdcheck fixtures/invalid-json.html | sed -n 3,5p
JSON-LD block 1 (line 5)
  error    invalid JSON at line 11, column 1: expected a quoted string

```

`--json` prints the same report as JSON: `source`, `ok`, `errors`, `warnings`, each block with its `index`, `line`, `valid_json`, `findings` and `entities` (each with `path`, `types` and `findings`), page-level `page` findings, `canonical` and `open_graph` (each with `key` and `content`). Each finding has a `level` (`error`, `warning` or `info`) and a `message`.

```sh
sdcheck --json fixtures/article.html | jq '{ok, errors, warnings}'
```

| Exit status | Meaning |
|---|---|
| 0 | The page has JSON-LD and no errors. Warnings and notes are allowed. |
| 1 | Structured data is missing or has at least one error. |
| 2 | Bad arguments, or the file or URL could not be read. |

URLs can be `http://` or `https://`. `sdcheck` follows up to 10 redirects, gives up after 30 seconds, and reads at most 10 MiB (local files have the same limit). Only a 2xx response counts as the page: anything else exits 2 and names the status, such as `HTTP 404 Not Found`. It allows `localhost` and private addresses, so you can check a local dev server or a staging site.

### In CI

```sh
cargo install --git https://github.com/coreyhaines31/rust-structured-data
sdcheck https://staging.example.com/pricing
```

The step fails when the page's structured data is missing or has errors.

## Test

```sh
cargo test                    # 37 unit and fixture tests, 11 integration and end-to-end tests
cargo clippy --all-targets
cargo build --release
```

The unit tests cover the JSON parser, the HTML scanner and entity decoding, every check, and the reports for each page in `fixtures/`. The tests in `tests/` run the `sdcheck` command, and the built binary, against those fixtures and a small HTTP server on `127.0.0.1:0` that the tests start themselves. They cover redirects, redirect loops, 404 and 500 responses, pages over 10 MiB, and a refused connection. They never reach the public internet.

CI (`.github/workflows/ci.yml`) runs the tests, clippy and a release build on stable Rust, and the tests again on Rust 1.85.1.

## Limits of v1

- It checks one page per run. It does not crawl.
- It reads only JSON-LD. Microdata and RDFa are not read.
- It checks field presence, not values: it does not check that dates are dates, URLs resolve, images exist, or enumerations such as `availability` use schema.org values.
- Subtypes are not mapped to their parents, so `NewsArticle` or `Restaurant` get only the `@context` and `@type` checks.
- Only top-level objects, `@graph` items, Product offers, FAQ questions and breadcrumb items are checked. Other nested objects, such as an `author` or `publisher`, are not.
- It reads the HTML the server sends. JSON-LD that JavaScript adds after the page loads is not seen.
- It does not follow `<meta http-equiv="refresh">`, does not send cookies, does not ask for compressed responses, and treats the page as UTF-8.
- It does not read a page from standard input: `-` is a file named `-`.
- The tests cover HTTP only, because they never use the public internet. HTTPS uses rustls with the bundled Mozilla root certificates, not the operating system's certificate store.

## Related

If you want help fixing or writing structured data, [Marketing Skills](https://marketing-skills.com) by Corey Haines includes SEO and schema skills for AI agents. [Magister](https://magistermarketing.com/) is a marketing agent platform that gives AI agents marketing context and tools.

## Other Rust primitives

Other small open-source tools in the same set of Rust primitives:

- [rust-analytics](https://github.com/coreyhaines31/rust-analytics): a small self-hosted collector for pageviews and custom events
- [rust-seo-crawler](https://github.com/coreyhaines31/rust-seo-crawler): crawls a site and reports SEO problems
- [rust-forms](https://github.com/coreyhaines31/rust-forms): a single-binary endpoint that stores HTML form submissions
- [rust-links](https://github.com/coreyhaines31/rust-links): a short-link and UTM redirector with click reports
- [rust-email-verifier](https://github.com/coreyhaines31/rust-email-verifier): checks whether an email address can receive mail
- [rust-sitemap](https://github.com/coreyhaines31/rust-sitemap): checks sitemaps and robots.txt, and generates sitemaps
- [rust-og-image](https://github.com/coreyhaines31/rust-og-image): writes 1200x630 Open Graph PNG images
- [rust-link-preview](https://github.com/coreyhaines31/rust-link-preview): reads a page's title, description, and Open Graph and Twitter tags
- [rust-uptime](https://github.com/coreyhaines31/rust-uptime): checks a site's status, response time, and TLS certificate expiry
- [rust-webhooks](https://github.com/coreyhaines31/rust-webhooks): stores incoming webhooks and forwards them with retries
- [rust-invoice](https://github.com/coreyhaines31/rust-invoice): renders an invoice PDF from JSON
- [rust-email-auth](https://github.com/coreyhaines31/rust-email-auth): checks a domain's SPF, DMARC, and DKIM records
- [rust-llms-txt](https://github.com/coreyhaines31/rust-llms-txt): checks that a site's llms.txt exists and has the usual shape

## License

MIT. See [LICENSE](LICENSE).
