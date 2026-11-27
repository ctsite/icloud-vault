//! The licences of the Rust crates the program is built from, checked in as
//! `docker/licenses/rust-crates.txt`; the container image ships it in
//! `/usr/share/doc/icloud-vault/licenses/`. A new or updated dependency
//! shows up in review as a change of that file.
//!
//! To update it: `ICV_UPDATE_LICENCES=1 cargo test -p icloud-vault --test licences`.
//!
//! The crates are those `cargo metadata` resolves for the image's two
//! platforms, reached from this package through normal dependencies (build
//! and development dependencies are not part of the program). Each crate's
//! licence files are copied from its package as published; a text shared by
//! several crates is written once.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const PLATFORMS: [&str; 2] = ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `cargo metadata` for one platform.
fn metadata(platform: &str) -> Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .current_dir(workspace())
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(["--filter-platform", platform])
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("cargo metadata prints JSON")
}

struct Crate {
    name: String,
    version: String,
    licence: String,
    repository: String,
    authors: Vec<String>,
    dir: PathBuf,
    licence_file: Option<String>,
}

/// The crates the program is made of, by name and version.
fn crates() -> BTreeMap<(String, String), Crate> {
    let mut out = BTreeMap::new();
    for platform in PLATFORMS {
        let m = metadata(platform);
        let members: BTreeSet<&str> = m["workspace_members"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let packages: HashMap<&str, &Value> = m["packages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["id"].as_str().unwrap(), p))
            .collect();
        let nodes: HashMap<&str, &Value> = m["resolve"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| (n["id"].as_str().unwrap(), n))
            .collect();
        let root = packages
            .values()
            .find(|p| p["name"] == "icloud-vault")
            .and_then(|p| p["id"].as_str())
            .expect("the package icloud-vault");
        let mut seen = BTreeSet::new();
        let mut todo = vec![root];
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            for dep in nodes[id]["deps"].as_array().unwrap() {
                let normal = dep["dep_kinds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|k| k["kind"].is_null());
                if normal {
                    todo.push(dep["pkg"].as_str().unwrap());
                }
            }
        }
        for id in seen {
            if members.contains(id) {
                continue;
            }
            let p = packages[id];
            let text = |key: &str| p[key].as_str().unwrap_or_default().to_owned();
            let c = Crate {
                name: text("name"),
                version: text("version"),
                licence: text("license"),
                repository: text("repository"),
                authors: p["authors"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
                dir: Path::new(p["manifest_path"].as_str().unwrap())
                    .parent()
                    .unwrap()
                    .to_owned(),
                licence_file: p["license_file"].as_str().map(str::to_owned),
            };
            out.entry((c.name.clone(), c.version.clone())).or_insert(c);
        }
    }
    out
}

/// The crate's licence files, by name, as published.
fn licence_files(c: &Crate) -> Vec<(String, String)> {
    let mut names: BTreeSet<String> = std::fs::read_dir(&c.dir)
        .unwrap_or_else(|e| panic!("{}: {e}", c.dir.display()))
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            let n = n.to_ascii_uppercase();
            ["LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"]
                .iter()
                .any(|p| n.starts_with(p))
        })
        .collect();
    if let Some(f) = &c.licence_file {
        names.insert(f.clone());
    }
    names
        .into_iter()
        .filter_map(|n| {
            let bytes = std::fs::read(c.dir.join(&n)).ok()?;
            Some((n, String::from_utf8_lossy(&bytes).into_owned()))
        })
        .collect()
}

/// A text as compared with the others: lines without trailing spaces, no
/// blank lines at either end.
fn tidy(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.join("\n").trim_matches('\n').to_owned()
}

fn render() -> String {
    let mut out = String::from(
        "Rust crates in the program icloud-vault\n\
         =======================================\n\
         \n\
         The program (/usr/local/lib/icloud-vault/icloud-vault in the container\n\
         image) is built from these Rust crates, each under its own licence, as\n\
         its package on crates.io states it. Their licence files follow each\n\
         crate; a text that several crates share is written out once, the first\n\
         time. Where a crate offers a choice of licences, the program uses it\n\
         under any one of them.\n\
         \n\
         The list is written by crates/icloud-vault/tests/licences.rs.\n",
    );
    // A text already written: where.
    let mut written: HashMap<String, String> = HashMap::new();
    for c in crates().values() {
        let title = format!("{} {}", c.name, c.version);
        out.push_str(&format!("\n\n{title}\n{}\n\n", "-".repeat(title.len())));
        if c.licence.is_empty() {
            out.push_str("Licence: see its licence file\n");
        } else {
            out.push_str(&format!("Licence: {}\n", c.licence));
        }
        if !c.repository.is_empty() {
            out.push_str(&format!("Source: {}\n", c.repository));
        }
        let files = licence_files(c);
        if files.is_empty() {
            out.push_str("The package has no licence file.");
            if !c.authors.is_empty() {
                out.push_str(&format!(" Authors: {}.", c.authors.join(", ")));
            }
            out.push('\n');
        }
        for (name, text) in files {
            let text = tidy(&text);
            if text.is_empty() {
                continue;
            }
            // The same words, laid out differently, are the same text.
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(first) = written.get(&words) {
                out.push_str(&format!("\n{name}: the same text as {first}.\n"));
            } else {
                out.push_str(&format!("\n{name}:\n\n{text}\n"));
                written.insert(words, format!("{name} of {title}"));
            }
        }
    }
    out
}

#[test]
fn the_checked_in_licences_match_the_dependencies() {
    let path = workspace().join("docker/licenses/rust-crates.txt");
    let want = render();
    if std::env::var_os("ICV_UPDATE_LICENCES").is_some() {
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        have == want,
        "{} is out of date; run ICV_UPDATE_LICENCES=1 cargo test -p icloud-vault --test licences",
        path.display()
    );
}
