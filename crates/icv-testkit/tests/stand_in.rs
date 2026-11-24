//! The stand-in program: what it prints, and that its services answer.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};

fn get(base: &str, path: &str) -> String {
    let host = base.trim_start_matches("http://");
    let mut s = TcpStream::connect(host).unwrap();
    s.write_all(
        format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn the_stand_in_prints_its_addresses_and_serves() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_icv-stand-in"))
        .args(["--items", "5", "--code", "654321", "--release", "1.2.3"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let icloud = lines.next().unwrap().unwrap();
    let github = lines.next().unwrap().unwrap();
    let info: serde_json::Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    let icloud = icloud
        .strip_prefix("ICV_TEST_ICLOUD_BASE=")
        .unwrap()
        .to_owned();
    let github = github
        .strip_prefix("ICV_TEST_GITHUB_API=")
        .unwrap()
        .to_owned();
    assert_eq!(info["icloud"], icloud.as_str());
    assert_eq!(info["items"], 5);
    assert_eq!(info["code"], "654321");
    assert_eq!(info["appleIds"][0], "ann@example.invalid");
    let r = get(&icloud, "/_stand-in/code?appleId=ann@example.invalid");
    assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    assert!(r.contains("\"code\":null"), "{r}");
    let r = get(&github, "/repos/ctsite/icloud-vault/releases");
    assert!(r.contains("\"tag_name\":\"v1.2.3\""), "{r}");
    let _ = child.kill();
    let _ = child.wait();
    // Wrong arguments: the usage, exit 2.
    let out = Command::new(env!("CARGO_BIN_EXE_icv-stand-in"))
        .args(["--code", "12"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: icv-stand-in"));
}
