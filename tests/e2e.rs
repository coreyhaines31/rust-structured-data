//! End-to-end tests of the `sdcheck` binary: local fixtures, and URLs served by a loopback
//! HTTP server. Nothing here touches the public internet.

mod common;

use common::Server;
use sdcheck::json::Value;
use std::process::Command;

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Run {
    fn has(&self, text: &str) -> bool {
        self.stdout.contains(text) || self.stderr.contains(text)
    }

    /// The `ok` field of the JSON report on stdout.
    fn json_ok(&self) -> bool {
        match Value::parse(&self.stdout).expect("stdout is JSON").get("ok") {
            Some(Value::Bool(ok)) => *ok,
            other => panic!("no boolean \"ok\": {other:?}"),
        }
    }
}

fn sdcheck(args: &[&str]) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_sdcheck"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run sdcheck");
    Run {
        code: out.status.code().expect("exit status"),
        stdout: String::from_utf8(out.stdout).unwrap(),
        stderr: String::from_utf8(out.stderr).unwrap(),
    }
}

#[track_caller]
fn expect(want: i32, args: &[&str]) -> Run {
    let r = sdcheck(args);
    assert_eq!(r.code, want, "sdcheck {args:?}\nstdout:\n{}\nstderr:\n{}", r.stdout, r.stderr);
    r
}

#[test]
fn fixtures_pass_and_fail_as_expected() {
    let r = expect(0, &["fixtures/article.html"]);
    assert!(r.has("PASS: 2 JSON-LD blocks, 2 entities, 0 errors, 0 warnings"));
    expect(0, &["fixtures/graph.html"]);
    let r = expect(1, &["fixtures/missing-fields.html"]);
    assert!(r.has("LocalBusiness: missing required \"address\""));
    let r = expect(1, &["fixtures/invalid-json.html"]);
    assert!(r.has("invalid JSON at line 11, column 1"));
    expect(1, &["fixtures/bad-context.html"]);
    let r = expect(1, &["fixtures/no-jsonld.html"]);
    assert!(r.has("no JSON-LD found"));
}

#[test]
fn json_output_parses() {
    let r = expect(0, &["--json", "fixtures/article.html"]);
    assert!(r.json_ok());
    let r = expect(1, &["--json", "fixtures/missing-fields.html"]);
    assert!(!r.json_ok());
}

#[test]
fn bad_arguments_and_unreadable_files_exit_2() {
    let r = expect(2, &["fixtures/does-not-exist.html"]);
    assert!(r.stderr.starts_with("sdcheck: could not read fixtures/does-not-exist.html"));
    assert_eq!(r.stdout, "");
    expect(2, &[]);
    let r = expect(2, &["--strict", "fixtures/article.html"]);
    assert_eq!(r.stderr, "sdcheck: unknown option --strict\nrun `sdcheck --help` for usage\n");
    expect(2, &["fixtures/article.html", "fixtures/graph.html"]);
}

#[test]
fn help_and_version() {
    let r = expect(0, &["--help"]);
    assert!(r.stdout.starts_with("usage: sdcheck [--json] <file-or-url>\n"));
    let r = expect(0, &["--version"]);
    assert_eq!(r.stdout, format!("sdcheck {}\n", env!("CARGO_PKG_VERSION")));
    assert!(r.has("sdcheck 0.1.0"));
}

#[test]
fn urls_from_a_local_server() {
    let server = Server::start(vec![]);
    let article = server.url("/article.html");
    let r = expect(0, &[&article]);
    assert!(r.has(&format!("sdcheck: {article}")));
    expect(1, &[&server.url("/missing-fields.html")]);
    expect(0, &[&server.url("/redirect")]);
    let nope = server.url("/nope.html");
    let r = expect(2, &[&nope]);
    assert!(r.has(&format!("could not fetch {nope}")));
    let r = expect(1, &["--json", &server.url("/no-jsonld.html")]);
    assert!(!r.json_ok());

    server.stop();
    let r = expect(2, &[&article]);
    assert!(r.has(&format!("could not fetch {article}")));
}
