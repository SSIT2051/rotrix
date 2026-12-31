//! The desktop shell must boot its engine and answer on the URL it prints.
//!
//! The manager spawns its scheduler, so a shell that starts the engine outside
//! a Tokio runtime panics before it can serve anything; this test runs the real
//! binary and asks it for a page.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};

#[test]
fn headless_shell_serves_the_dashboard() {
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rotrix-desktop"))
        .args([
            "--headless",
            "--port",
            "0",
            "--data-dir",
            home.path().to_str().unwrap(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn rotrix-desktop");

    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    let authority = line
        .trim()
        .rsplit_once("http://")
        .map(|(_, rest)| rest.to_string())
        .unwrap_or_else(|| panic!("unexpected banner: {line:?}"));

    let health = get(&authority, "/healthz");
    assert!(health.contains("\"ok\":true"), "healthz said {health:?}");
    let page = get(&authority, "/");
    let head = &page[..200.min(page.len())];
    assert!(page.contains("Dashboard"), "dashboard page said {head:?}");

    child.kill().ok();
    child.wait().ok();
}

fn get(authority: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(authority).expect("connect to the shell");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}
