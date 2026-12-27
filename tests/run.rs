//! Tests of `sdcheck::run` with captured output, local files and a loopback HTTP server.

mod common;

use common::{Route, Server};
use sdcheck::json::Value;

struct Output {
    code: u8,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str]) -> Output {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = sdcheck::run(args, &mut out, &mut err);
    Output { code, stdout: String::from_utf8(out).unwrap(), stderr: String::from_utf8(err).unwrap() }
}

/// A fresh directory for one test's files.
fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("sdcheck-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn run_checks_a_file_and_exits_by_the_result() {
    let dir = temp_dir("files");
    let good = dir.join("good.html");
    let bad = dir.join("bad.html");
    std::fs::write(
        &good,
        r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"WebSite","name":"A","url":"https://a.test/"}</script>"#,
    )
    .unwrap();
    std::fs::write(&bad, "<p>nothing here</p>").unwrap();

    let o = run(&[good.to_str().unwrap()]);
    assert_eq!(o.code, 0);
    assert!(o.stdout.contains("\nPASS: 1 JSON-LD block, 1 entity, 0 errors, 0 warnings\n"), "{}", o.stdout);
    assert_eq!(o.stderr, "");

    let o = run(&["--json", bad.to_str().unwrap()]);
    assert_eq!(o.code, 1);
    let v = Value::parse(&o.stdout).unwrap();
    assert_eq!(v.get("ok"), Some(&Value::Bool(false)));
    assert_eq!(v.get("source").and_then(Value::as_str), bad.to_str());
}

#[test]
fn run_exits_2_when_the_page_cannot_be_read() {
    let o = run(&["missing.html"]);
    assert_eq!(o.code, 2);
    assert!(o.stderr.starts_with("sdcheck: could not read missing.html"), "{}", o.stderr);
    assert_eq!(o.stdout, "");

    let o = run(&[]);
    assert_eq!(o.code, 2);
    assert_eq!(o.stderr, "sdcheck: give a file or URL to check\nrun `sdcheck --help` for usage\n");
}

#[test]
fn run_refuses_a_file_over_10_mib() {
    let dir = temp_dir("big");
    let big = dir.join("big.html");
    std::fs::write(&big, vec![b' '; 10 * 1024 * 1024 + 1]).unwrap();
    let o = run(&[big.to_str().unwrap()]);
    assert_eq!(o.code, 2);
    assert!(o.stderr.contains("is larger than 10485760 bytes"), "{}", o.stderr);
}

#[test]
fn run_fetches_a_url() {
    let server = Server::start(vec![
        Route::new(
            "/post",
            200,
            r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"Article"}</script>"#,
        ),
        Route::new("/gone", 404, "not found"),
        Route::new("/broken", 500, "oops"),
    ]);

    let post = server.url("/post");
    let o = run(&[&post]);
    assert_eq!(o.code, 1);
    assert!(o.stdout.starts_with(&format!("sdcheck: {post}\n")), "{}", o.stdout);
    assert!(o.stdout.contains("error    Article: missing required \"headline\""), "{}", o.stdout);

    let gone = server.url("/gone");
    let o = run(&[&gone]);
    assert_eq!(o.code, 2);
    assert_eq!(o.stderr, format!("sdcheck: could not fetch {gone}: GET {gone}: HTTP 404 Not Found\n"));

    let o = run(&[&server.url("/broken")]);
    assert_eq!(o.code, 2);
    assert!(o.stderr.contains("HTTP 500 Internal Server Error"), "{}", o.stderr);
}

#[test]
fn run_follows_redirects_but_not_forever() {
    let server = Server::start(vec![]);
    let o = run(&[&server.url("/redirect")]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    // The report names the URL that was asked for, not where it redirected.
    assert!(o.stdout.starts_with(&format!("sdcheck: {}\n", server.url("/redirect"))));

    let o = run(&[&server.url("/loop")]);
    assert_eq!(o.code, 2);
    assert!(o.stderr.starts_with(&format!("sdcheck: could not fetch {}", server.url("/loop"))), "{}", o.stderr);
}

#[test]
fn run_refuses_a_url_over_10_mib() {
    let server = Server::start(vec![]);
    let o = run(&[&server.url("/big")]);
    assert_eq!(o.code, 2);
    assert!(o.stderr.contains("the page is larger than 10485760 bytes"), "{}", o.stderr);
}
