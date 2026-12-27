//! `sdcheck` checks the JSON-LD structured data on one HTML page, read from a file or a URL.
//!
//! The library holds everything the binary does: [`run`] takes the command-line arguments and
//! returns the exit status, and [`analyze`] checks one page that is already in memory.

mod check;
mod entities;
pub mod json;
mod page;
mod report;

use std::io::{Read, Write};
use std::time::Duration;

pub use check::{check_block, Block, Entity, Finding, Level};
pub use page::{scan, Meta, Page, Script};
pub use report::{analyze, Report, BASIC_OPEN_GRAPH};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The largest page sdcheck reads, from a file or a URL.
pub const MAX_PAGE_BYTES: u64 = 10 * 1024 * 1024;

/// How many redirects a URL fetch follows.
pub const MAX_REDIRECTS: u32 = 10;

/// How long a URL fetch may take in total.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

pub const USAGE: &str = "usage: sdcheck [--json] <file-or-url>

Checks the JSON-LD structured data on one HTML page.

  <file-or-url>  a local HTML file, or an http:// or https:// URL
  --json         print the report as JSON instead of text
  --help         print this help
  --version      print the version

Exit status: 0 when the page has JSON-LD and no errors, 1 when structured
data is missing or invalid, 2 when the page could not be read.

";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Check { target: String, json: bool },
    Help,
    Version,
    Usage { problem: String },
}

/// Reads the arguments after the program name.
pub fn parse_args<S: AsRef<str>>(args: &[S]) -> Command {
    let mut json = false;
    let mut target: Option<String> = None;
    for a in args {
        let a = a.as_ref();
        match a {
            "--help" | "-h" => return Command::Help,
            "--version" => return Command::Version,
            "--json" => json = true,
            _ if a.starts_with('-') && a != "-" => return Command::Usage { problem: format!("unknown option {a}") },
            _ if target.is_some() => return Command::Usage { problem: "give one file or URL".into() },
            _ => target = Some(a.to_string()),
        }
    }
    match target {
        Some(target) => Command::Check { target, json },
        None => Command::Usage { problem: "give a file or URL to check".into() },
    }
}

/// Whether `target` is an `http://` or `https://` URL rather than a file path.
pub fn is_url(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Fetches `url`, following up to [`MAX_REDIRECTS`] redirects, and returns the body as text.
/// Only a 2xx response counts; anything else is an error naming the status.
pub fn fetch(url: &str) -> Result<String, String> {
    let fail = |e: ureq::Error| format!("GET {url}: {e}");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(FETCH_TIMEOUT))
        .max_redirects(MAX_REDIRECTS)
        .http_status_as_error(false)
        .user_agent(format!("sdcheck/{VERSION}"))
        .build()
        .into();
    let mut resp = agent.get(url).call().map_err(fail)?;
    let status = resp.status();
    if !status.is_success() {
        let reason = status.canonical_reason().map(|r| format!(" {r}")).unwrap_or_default();
        return Err(format!("GET {url}: HTTP {}{reason}", status.as_u16()));
    }
    let body = resp.body_mut().with_config().limit(MAX_PAGE_BYTES).read_to_vec().map_err(|e| match e {
        ureq::Error::BodyExceedsLimit(_) => format!("GET {url}: the page is larger than {MAX_PAGE_BYTES} bytes"),
        e => fail(e),
    })?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Reads the page at `target`, a file path or URL, or returns why it could not.
pub fn load(target: &str) -> Result<String, String> {
    if is_url(target) {
        return fetch(target).map_err(|e| format!("could not fetch {target}: {e}"));
    }
    let read = || -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        std::fs::File::open(target)?.take(MAX_PAGE_BYTES + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = read().map_err(|e| format!("could not read {target}: {e}"))?;
    if bytes.len() as u64 > MAX_PAGE_BYTES {
        return Err(format!("{target} is larger than {MAX_PAGE_BYTES} bytes"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Runs the command for `args`, the arguments after the program name, writing the report to
/// `out` and problems to `err`. Returns the exit status.
pub fn run<S: AsRef<str>>(args: &[S], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    // A closed stdout or stderr, such as `sdcheck page.html | head -1`, is not an error here.
    match parse_args(args) {
        Command::Help => {
            let _ = out.write_all(USAGE.as_bytes());
            0
        }
        Command::Version => {
            let _ = writeln!(out, "sdcheck {VERSION}");
            0
        }
        Command::Usage { problem } => {
            let _ = writeln!(err, "sdcheck: {problem}\nrun `sdcheck --help` for usage");
            2
        }
        Command::Check { target, json } => {
            let page = match load(&target) {
                Ok(page) => page,
                Err(problem) => {
                    let _ = writeln!(err, "sdcheck: {problem}");
                    return 2;
                }
            };
            let report = analyze(&target, &page);
            let text = if json { report.json() } else { report.text() };
            let _ = out.write_all(text.as_bytes());
            report.exit_code()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(target: &str, json: bool) -> Command {
        Command::Check { target: target.into(), json }
    }

    fn usage(problem: &str) -> Command {
        Command::Usage { problem: problem.into() }
    }

    #[test]
    fn parse_args_reads_one_target_and_json() {
        assert_eq!(parse_args(&["page.html"]), check("page.html", false));
        assert_eq!(parse_args(&["--json", "https://a.test/"]), check("https://a.test/", true));
        assert_eq!(parse_args(&["https://a.test/", "--json"]), check("https://a.test/", true));
        assert_eq!(parse_args(&["-"]), check("-", false));
        assert_eq!(parse_args(&["x", "--help"]), Command::Help);
        assert_eq!(parse_args(&["-h"]), Command::Help);
        assert_eq!(parse_args(&["--version"]), Command::Version);
        assert_eq!(parse_args::<&str>(&[]), usage("give a file or URL to check"));
        assert_eq!(parse_args(&["--json"]), usage("give a file or URL to check"));
        assert_eq!(parse_args(&["a", "b"]), usage("give one file or URL"));
        assert_eq!(parse_args(&["--xml", "a"]), usage("unknown option --xml"));
    }

    #[test]
    fn is_url_only_takes_http_and_https() {
        assert!(is_url("https://a.test/") && is_url("HTTP://a.test/"));
        assert!(!is_url("httpdocs/index.html") && !is_url("ftp://a.test/"));
    }
}
