//! Releases as published on GitHub: versions, notes, and the image a
//! release installs.
//!
//! A release of the service is a GitHub release of the repository, tagged
//! `v<version>` (SemVer). Its notes are Markdown written by people:
//!
//! ```markdown
//! One sentence on what is new: the first paragraph.
//!
//! ## Added
//! - ...
//! ## Fixed
//! - ...
//! ## Before you upgrade
//! - ...
//!
//! Image: `ghcr.io/ctsite/icloud-vault@sha256:<64 hex digits>`
//! Requires package: 1.2.0
//! ```
//!
//! The `Image:` line names the multi-platform image by digest; only the
//! project's own repositories are accepted ([`ImageRef::parse`]), so a
//! release can never make the service pull anything else. `Requires
//! package:` (optional) is the oldest QNAP package that can run the
//! release. Headings may be of any level; the three groups are matched
//! without regard to case.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The project's repository on GitHub.
pub const REPOSITORY: &str = "ctsite/icloud-vault";
/// The QNAP package's repository on GitHub.
pub const PACKAGE_REPOSITORY: &str = "ctsite/icloud-vault-qnap";
/// Where the source code is.
pub const SOURCE_URL: &str = "https://github.com/ctsite/icloud-vault";

/// The image repositories a release may name.
pub const IMAGE_REPOSITORIES: &[&str] = &[
    "ghcr.io/ctsite/icloud-vault",
    "docker.io/ctsite/icloud-vault",
];

/// A release's notes in three groups (English, as written on GitHub).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ReleaseNotes {
    pub added: Vec<String>,
    pub fixed: Vec<String>,
    /// Things to know before upgrading.
    pub notes: Vec<String>,
}

/// A release, as the website shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    pub published_at: String,
    /// A preview (pre-release).
    pub prerelease: bool,
    /// One sentence on what is new.
    pub summary: String,
    pub notes: ReleaseNotes,
    /// The release page on GitHub.
    pub url: String,
}

/// A release with what the service needs to install it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownRelease {
    #[serde(flatten)]
    pub release: Release,
    /// The image, by digest; `None` when the notes name none (then it can
    /// only be installed on the host).
    pub image: Option<ImageRef>,
    /// The oldest QNAP package that can run it.
    pub requires_package: Option<String>,
}

/// An image of the project, by digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageRef {
    /// `ghcr.io/ctsite/icloud-vault`.
    pub repository: String,
    /// `sha256:<64 hex digits>`.
    pub digest: String,
}

impl ImageRef {
    /// `repository@digest`, or `None` unless the repository is one of the
    /// project's ([`IMAGE_REPOSITORIES`]; `ctsite/icloud-vault` is Docker
    /// Hub's) and the digest a SHA-256. Debug builds also accept loopback
    /// registries (`127.0.0.1:<port>/...`, `localhost:<port>/...`), for
    /// tests against a local registry.
    pub fn parse(text: &str) -> Option<Self> {
        let (repo, digest) = text.trim().split_once('@')?;
        let hex = digest.strip_prefix("sha256:")?;
        if hex.len() != 64 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return None;
        }
        let repo = repo.to_ascii_lowercase();
        let repo = if repo.matches('/').count() == 1 && !repo.contains('.') && !repo.contains(':') {
            format!("docker.io/{repo}")
        } else {
            repo
        };
        if !(IMAGE_REPOSITORIES.contains(&repo.as_str()) || loopback_registry(&repo)) {
            return None;
        }
        Some(Self {
            repository: repo,
            digest: digest.to_owned(),
        })
    }

    /// `repository@digest`.
    pub fn reference(&self) -> String {
        format!("{}@{}", self.repository, self.digest)
    }
}

#[cfg(debug_assertions)]
fn loopback_registry(repo: &str) -> bool {
    let Some((host, path)) = repo.split_once('/') else {
        return false;
    };
    let Some((name, port)) = host.rsplit_once(':') else {
        return false;
    };
    matches!(name, "127.0.0.1" | "localhost")
        && port.parse::<u16>().is_ok()
        && !path.is_empty()
        && path
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"/._-".contains(&b))
}

#[cfg(not(debug_assertions))]
fn loopback_registry(_repo: &str) -> bool {
    false
}

/// A version: SemVer, with or without a leading `v`.
pub fn parse_version(text: &str) -> Option<semver::Version> {
    let t = text.trim();
    let t = t.strip_prefix('v').unwrap_or(t);
    semver::Version::parse(t).ok()
}

/// Compares two version strings; unparsable ones sort first.
pub fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    match (parse_version(a), parse_version(b)) {
        (Some(x), Some(y)) => x.cmp_precedence(&y),
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

/// A release as GitHub's REST API lists it (the fields used).
#[derive(Debug, Deserialize)]
pub struct GithubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    pub published_at: Option<String>,
    pub body: Option<String>,
    pub html_url: Option<String>,
}

/// The releases of `repository` from GitHub's answer: drafts and tags
/// that are not versions are left out; newest first.
pub fn from_github(repository: &str, list: Vec<GithubRelease>) -> Vec<KnownRelease> {
    let mut out: Vec<KnownRelease> = list
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let v = parse_version(&r.tag_name)?;
            let body = r.body.unwrap_or_default();
            let parsed = parse_notes(&body);
            // Only links to the repository's own pages are passed on.
            let own = format!("https://github.com/{repository}/");
            let url = r
                .html_url
                .filter(|u| u.starts_with(&own) && !u.contains(['"', '<', '>', ' ']))
                .unwrap_or_else(|| format!("{own}releases/tag/{}", r.tag_name));
            Some(KnownRelease {
                release: Release {
                    version: v.to_string(),
                    published_at: r.published_at.unwrap_or_default(),
                    prerelease: r.prerelease || !v.pre.is_empty(),
                    summary: parsed.summary,
                    notes: parsed.notes,
                    url,
                },
                image: parsed.image,
                requires_package: parsed.requires_package,
            })
        })
        .collect();
    out.sort_by(|a, b| compare(&b.release.version, &a.release.version));
    out.dedup_by(|a, b| a.release.version == b.release.version);
    out
}

/// What a release's notes say.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedNotes {
    pub summary: String,
    pub notes: ReleaseNotes,
    pub image: Option<ImageRef>,
    pub requires_package: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    None,
    Added,
    Fixed,
    Notes,
    Other,
}

/// Longest text kept from a note or the summary.
const MAX_TEXT: usize = 600;
/// Most items kept per group.
const MAX_ITEMS: usize = 50;

fn clip(text: &str) -> String {
    let t: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect();
    t.trim().to_owned()
}

/// Reads a release's Markdown notes.
pub fn parse_notes(body: &str) -> ParsedNotes {
    let mut out = ParsedNotes::default();
    let mut group = Group::None;
    let mut paragraph: Vec<String> = Vec::new();
    let mut summary_done = false;
    let mut current: Option<String> = None;

    let flush_item = |group: Group, current: &mut Option<String>, notes: &mut ReleaseNotes| {
        if let Some(item) = current.take() {
            let list = match group {
                Group::Added => &mut notes.added,
                Group::Fixed => &mut notes.fixed,
                Group::Notes => &mut notes.notes,
                Group::None | Group::Other => return,
            };
            let item = clip(&item);
            if !item.is_empty() && list.len() < MAX_ITEMS {
                list.push(item);
            }
        }
    };

    for raw in body.lines() {
        let line = raw.trim_end();
        let t = line.trim();
        // Machine-readable lines, wherever they are.
        if let Some(rest) = strip_label(t, "image:") {
            let rest = rest.trim().trim_matches('`');
            if out.image.is_none() {
                out.image = ImageRef::parse(rest);
            }
            continue;
        }
        if let Some(rest) = strip_label(t, "requires package:") {
            let rest = rest.trim().trim_matches('`');
            if let Some(v) = parse_version(rest) {
                out.requires_package = Some(v.to_string());
            }
            continue;
        }
        if t.starts_with('#') {
            flush_item(group, &mut current, &mut out.notes);
            let title = t.trim_start_matches('#').trim().to_ascii_lowercase();
            group = match title.as_str() {
                "added" | "new" | "what's new" => Group::Added,
                "fixed" | "fixes" => Group::Fixed,
                "before you upgrade" | "notes" | "upgrade notes" => Group::Notes,
                _ => Group::Other,
            };
            if !paragraph.is_empty() && !summary_done {
                out.summary = clip(&paragraph.join(" "));
                summary_done = true;
            }
            paragraph.clear();
            continue;
        }
        if group == Group::None && !summary_done {
            if t.is_empty() {
                if !paragraph.is_empty() {
                    out.summary = clip(&paragraph.join(" "));
                    summary_done = true;
                    paragraph.clear();
                }
            } else if !t.starts_with(['-', '*', '>', '|', '`', '<']) {
                paragraph.push(t.to_owned());
            }
            continue;
        }
        if let Some(item) = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .or_else(|| t.strip_prefix("+ "))
        {
            flush_item(group, &mut current, &mut out.notes);
            current = Some(item.trim().to_owned());
        } else if t.is_empty() {
            flush_item(group, &mut current, &mut out.notes);
        } else if let Some(c) = current.as_mut()
            && raw.starts_with([' ', '\t'])
        {
            // A wrapped item goes on on the next, indented line.
            c.push(' ');
            c.push_str(t);
        } else {
            flush_item(group, &mut current, &mut out.notes);
        }
    }
    flush_item(group, &mut current, &mut out.notes);
    if !summary_done && !paragraph.is_empty() {
        out.summary = clip(&paragraph.join(" "));
    }
    out
}

fn strip_label<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let head = line.get(..label.len())?;
    head.eq_ignore_ascii_case(label)
        .then(|| &line[label.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn notes_in_three_groups_with_the_image() {
        let body = format!(
            "Grouping by place, and a fix for shared photos showing twice.\n\
             More words of the same paragraph.\n\n\
             ## Added\n- Groups by place,\n  so trips stay together.\n- Lens filters.\n\n\
             ### Fixed\n* Shared photos appeared twice.\n\n\
             ## Before you upgrade\n- The first start updates the database.\n\n\
             ## Thanks\n- Someone\n\n\
             Image: `ghcr.io/ctsite/icloud-vault@{DIGEST}`\nRequires package: v1.2.0\n"
        );
        let p = parse_notes(&body);
        assert_eq!(
            p.summary,
            "Grouping by place, and a fix for shared photos showing twice. More words of the same paragraph."
        );
        assert_eq!(
            p.notes.added,
            vec!["Groups by place, so trips stay together.", "Lens filters."]
        );
        assert_eq!(p.notes.fixed, vec!["Shared photos appeared twice."]);
        assert_eq!(p.notes.notes, vec!["The first start updates the database."]);
        let image = p.image.unwrap();
        assert_eq!(image.repository, "ghcr.io/ctsite/icloud-vault");
        assert_eq!(image.digest, DIGEST);
        assert_eq!(p.requires_package.as_deref(), Some("1.2.0"));
    }

    #[test]
    fn only_the_projects_images_by_digest() {
        assert!(ImageRef::parse(&format!("ghcr.io/ctsite/icloud-vault@{DIGEST}")).is_some());
        let hub = ImageRef::parse(&format!("ctsite/icloud-vault@{DIGEST}")).unwrap();
        assert_eq!(hub.repository, "docker.io/ctsite/icloud-vault");
        for bad in [
            format!("ghcr.io/someone/icloud-vault@{DIGEST}"),
            format!("evil.example/ctsite/icloud-vault@{DIGEST}"),
            "ghcr.io/ctsite/icloud-vault:latest".to_owned(),
            "ghcr.io/ctsite/icloud-vault@sha256:abc".to_owned(),
            format!("ghcr.io/ctsite/icloud-vault@{}", DIGEST.to_uppercase()),
            format!("alpine@{DIGEST}"),
        ] {
            assert!(ImageRef::parse(&bad).is_none(), "{bad}");
        }
        // Loopback registries: debug builds only.
        assert_eq!(
            ImageRef::parse(&format!("127.0.0.1:5000/icv-test@{DIGEST}")).is_some(),
            cfg!(debug_assertions)
        );
        assert!(ImageRef::parse(&format!("10.0.0.1:5000/icv-test@{DIGEST}")).is_none());
    }

    #[test]
    fn versions_sort_by_precedence() {
        use std::cmp::Ordering::*;
        assert_eq!(compare("1.4.0", "1.3.2"), Greater);
        assert_eq!(compare("v1.5.0-beta.2", "1.4.0"), Greater);
        assert_eq!(compare("1.5.0-beta.2", "1.5.0"), Less);
        assert_eq!(compare("1.5.0-beta.10", "1.5.0-beta.2"), Greater);
        assert_eq!(compare("1.0.0+build", "1.0.0"), Equal);
        assert_eq!(compare("nonsense", "0.0.1"), Less);
    }

    #[test]
    fn github_list_newest_first_without_drafts() {
        let list: Vec<GithubRelease> = serde_json::from_value(serde_json::json!([
            {"tag_name": "v1.3.2", "prerelease": false, "published_at": "2026-11-01T00:00:00Z",
             "body": "Fixes.", "html_url": "https://github.com/ctsite/icloud-vault/releases/tag/v1.3.2"},
            {"tag_name": "v1.5.0-beta.2", "prerelease": true, "published_at": "2026-11-20T00:00:00Z",
             "body": "Preview.", "html_url": "https://evil.example/x"},
            {"tag_name": "v1.4.0", "draft": true},
            {"tag_name": "nightly", "published_at": "2026-11-21T00:00:00Z"},
            {"tag_name": "1.4.0", "published_at": "2026-11-18T00:00:00Z", "body": null}
        ]))
        .unwrap();
        let r = from_github(REPOSITORY, list);
        let versions: Vec<_> = r.iter().map(|x| x.release.version.as_str()).collect();
        assert_eq!(versions, vec!["1.5.0-beta.2", "1.4.0", "1.3.2"]);
        assert!(r[0].release.prerelease);
        assert_eq!(
            r[0].release.url,
            "https://github.com/ctsite/icloud-vault/releases/tag/v1.5.0-beta.2"
        );
        assert!(r[1].image.is_none());
    }
}
