//! A tiny HTTP/1.1 server on 127.0.0.1 for the tests. It serves the files in `fixtures/`, a
//! few fixed routes, and 404 for everything else. Nothing in the tests touches the internet.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

/// A running server. It stops when the test process exits, or earlier with [`Server::stop`].
pub struct Server {
    pub addr: SocketAddr,
    stopping: Arc<AtomicBool>,
}

/// One fixed route: path, status, extra headers, and body.
pub struct Route {
    pub path: &'static str,
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Route {
    pub fn new(path: &'static str, status: u16, body: impl Into<Vec<u8>>) -> Route {
        Route { path, status, headers: vec![], body: body.into() }
    }

    pub fn redirect(path: &'static str, to: &str) -> Route {
        Route { path, status: 302, headers: vec![("Location", to.to_string())], body: vec![] }
    }
}

impl Server {
    /// Starts a server with the standard routes: `/redirect` (302 to `/article.html`), `/loop`
    /// (302 to itself), `/big` (a page over 10 MiB), plus `routes`.
    pub fn start(mut routes: Vec<Route>) -> Server {
        routes.push(Route::redirect("/redirect", "/article.html"));
        routes.push(Route::redirect("/loop", "/loop"));
        routes.push(Route::new("/big", 200, vec![b' '; 10 * 1024 * 1024 + 1]));
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        let addr = listener.local_addr().unwrap();
        let routes = Arc::new(routes);
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { break };
                let routes = routes.clone();
                thread::spawn(move || serve(stream, &routes));
            }
        });
        Server { addr, stopping }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// Closes the listening socket, so later connections are refused.
    pub fn stop(self) {
        self.stopping.store(true, Ordering::SeqCst);
        // Wake the accept loop so it sees the flag and drops the socket, then wait for that.
        for _ in 0..50 {
            if TcpStream::connect(self.addr).is_err() {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

fn serve(mut stream: TcpStream, routes: &[Route]) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
        return;
    }
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
    }
    let path = request_line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let (status, headers, body) = if let Some(r) = routes.iter().find(|r| r.path == path) {
        (r.status, r.headers.clone(), r.body.clone())
    } else {
        let name = path.trim_start_matches('/');
        let file = fixtures().join(name);
        match std::fs::read(&file) {
            Ok(body) if !name.is_empty() && !name.contains("..") => {
                (200, vec![("Content-Type", "text/html; charset=utf-8".to_string())], body)
            }
            _ => (404, vec![], b"not found".to_vec()),
        }
    };
    let reason = match status {
        200 => "OK",
        302 => "Found",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Other",
    };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
}
