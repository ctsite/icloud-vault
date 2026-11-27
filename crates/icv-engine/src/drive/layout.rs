//! Where the items of an account's drive go under its files folder, which
//! of them are shown and backed up, and the renames on disk when iCloud
//! renamed or moved something.
//!
//! The files folder mirrors iCloud Drive: the user's own folders and files
//! at its top, each app's folder (Pages, Numbers, ...) under the app's
//! name. Each name becomes one path component as for photos (NFC, no
//! characters SMB refuses, no leading dot, not a device name, at most 200
//! bytes); two items whose names collide in a folder (case and Unicode
//! form aside) are told apart as photos are: the later one gets
//! `_<id>` before its extension.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use icv_catalog::{
    APP_DOCUMENTS_DOC, Area, CLOUD_DOCS_ZONE, DRIVE_ROOT_DOC, DriveItemId, DriveKind, DriveLayout,
    DriveTreeRow, IcloudState,
};
use serde::{Deserialize, Serialize};

use crate::error::{EngineError, Result};
use crate::fsx;
use crate::layout::{collision_name, fold, sanitize_component, sanitize_file_name};

/// What an account backs up of its drive (the catalog's `files_options`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesOptions {
    /// Keys of the top-level folders to back up; `None`: every one.
    pub folders: Option<Vec<String>>,
    /// When the choice was made (ms): a top-level folder iCloud created
    /// later is new.
    pub chosen_at: Option<i64>,
    /// Back up top-level folders added later.
    pub new_folders: bool,
    /// Name patterns (`*` for any text), case aside.
    pub exclude: Vec<String>,
    /// Files larger are not downloaded.
    pub max_file_bytes: Option<u64>,
}

impl Default for FilesOptions {
    fn default() -> Self {
        Self {
            folders: None,
            chosen_at: None,
            new_folders: true,
            exclude: Vec::new(),
            max_file_bytes: None,
        }
    }
}

impl FilesOptions {
    pub fn parse(v: &serde_json::Value) -> Result<Self> {
        if v.is_null() {
            return Ok(Self::default());
        }
        serde_json::from_value(v.clone())
            .map_err(|e| EngineError::Config(format!("files options: {e}")))
    }

    /// Whether a top-level folder is backed up: chosen, or created in
    /// iCloud after the choice while new folders are taken too.
    pub fn folder_wanted(&self, key: &str, birth_ms: Option<i64>) -> bool {
        match &self.folders {
            None => true,
            Some(list) => {
                list.iter().any(|k| k == key)
                    || (self.new_folders
                        && birth_ms
                            .zip(self.chosen_at)
                            .is_some_and(|(born, chosen)| born > chosen))
            }
        }
    }

    fn excluded(&self, name: &str) -> bool {
        self.exclude.iter().any(|p| glob_match(p, name))
    }
}

/// The key of a top-level folder in [`FilesOptions::folders`]: an app's
/// folder by its zone, the user's own folders by their document id.
pub fn top_key(zone_name: &str, doc: &str) -> String {
    if zone_name != CLOUD_DOCS_ZONE && doc == APP_DOCUMENTS_DOC {
        format!("app:{zone_name}")
    } else {
        format!("d:{doc}")
    }
}

/// `*` matches any text; case does not matter.
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut i, mut j) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while j < n.len() {
        if i < p.len() && p[i] != '*' && p[i] == n[j] {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

/// The planned layout: what to record, and the renames done on disk.
#[derive(Debug, Default)]
pub struct Plan {
    pub changes: Vec<DriveLayout>,
    /// Items renamed or moved on disk.
    pub moved: u64,
}

struct Node<'a> {
    row: &'a DriveTreeRow,
    parent: Option<usize>,
}

/// Lays the tree out and renames what moved on disk. `root` is the files
/// folder.
pub fn plan(rows: &[DriveTreeRow], options: &FilesOptions, root: &Path) -> Result<Plan> {
    let index: HashMap<(icv_catalog::DriveZoneId, &str), usize> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| ((r.zone, r.doc.as_str()), i))
        .collect();
    let drive_root = rows
        .iter()
        .position(|r| r.zone_name == CLOUD_DOCS_ZONE && r.doc == DRIVE_ROOT_DOC);
    let nodes: Vec<Node<'_>> = rows
        .iter()
        .map(|r| {
            let parent = if r.zone_name == CLOUD_DOCS_ZONE && r.doc == DRIVE_ROOT_DOC {
                None
            } else if r.zone_name != CLOUD_DOCS_ZONE && r.doc == APP_DOCUMENTS_DOC {
                drive_root
            } else {
                r.parent_doc
                    .as_deref()
                    .and_then(|p| index.get(&(r.zone, p)).copied())
            };
            Node { row: r, parent }
        })
        .collect();

    // Depth-first order from the root: parents before children.
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(p) = n.parent {
            children.entry(p).or_default().push(i);
        }
    }
    let mut in_tree = vec![false; nodes.len()];
    let mut path: Vec<Option<String>> = vec![None; nodes.len()];
    let mut search: Vec<String> = vec![String::new(); nodes.len()];
    let mut selected = vec![false; nodes.len()];
    let mut top_selected = vec![true; nodes.len()];
    // The state in iCloud each item has in effect: its own, or that of a
    // folder above that is in Recently Deleted or gone.
    let own = |r: &DriveTreeRow| {
        if r.icloud_inherited {
            IcloudState::Present
        } else {
            r.icloud_state
        }
    };
    let mut effective: Vec<(IcloudState, Option<i64>)> =
        rows.iter().map(|r| (own(r), r.left_icloud_at)).collect();
    let mut order = Vec::new();
    if let Some(r) = drive_root {
        in_tree[r] = true;
        selected[r] = true;
        let mut stack = vec![r];
        let mut seen = HashSet::new();
        while let Some(i) = stack.pop() {
            if !seen.insert(i) {
                continue;
            }
            order.push(i);
            if let Some(cs) = children.get(&i) {
                // Older items first: they keep their names in a collision.
                // The zone's hidden `.Trash` folder is never shown.
                let mut cs: Vec<usize> = cs
                    .iter()
                    .copied()
                    .filter(|&c| !nodes[c].row.trash_dir)
                    .collect();
                cs.sort_by_key(|&c| (nodes[c].row.first_seen_at, nodes[c].row.id));
                // Names already on disk keep theirs.
                let mut taken: HashMap<String, DriveItemId> = HashMap::new();
                let base = path[i].clone();
                let mut wanted: Vec<(usize, String)> = Vec::new();
                for &c in &cs {
                    let row = nodes[c].row;
                    let name = component(row);
                    let full = match &base {
                        Some(b) => format!("{b}/{name}"),
                        None => name,
                    };
                    wanted.push((c, full));
                }
                // Pass 1: an item whose recorded path is the one it wants.
                let mut placed: HashMap<usize, String> = HashMap::new();
                for (c, full) in &wanted {
                    if nodes[*c].row.local_path.as_deref() == Some(full.as_str())
                        && !taken.contains_key(&fold(full))
                    {
                        taken.insert(fold(full), nodes[*c].row.id);
                        placed.insert(*c, full.clone());
                    }
                }
                // Pass 2: the others, by age.
                for (c, full) in &wanted {
                    if placed.contains_key(c) {
                        continue;
                    }
                    let row = nodes[*c].row;
                    let mut candidate = full.clone();
                    let key = format!("{}/{}", row.zone_name, row.doc);
                    let mut n = 0;
                    while taken.contains_key(&fold(&candidate)) {
                        candidate = collision_name(full, &key, n);
                        n += 1;
                    }
                    taken.insert(fold(&candidate), row.id);
                    placed.insert(*c, candidate);
                }
                for &c in &cs {
                    in_tree[c] = true;
                    path[c] = placed.remove(&c);
                    if own(nodes[c].row) == IcloudState::Present
                        && effective[i].0 != IcloudState::Present
                    {
                        effective[c] = effective[i];
                    }
                    let parent_name = if Some(i) == drive_root {
                        String::new()
                    } else {
                        display(nodes[i].row)
                    };
                    search[c] = [search[i].as_str(), parent_name.as_str()]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let row = nodes[c].row;
                    // The top-level choice, the exclusions, the size limit.
                    let wanted_top = if Some(i) == drive_root {
                        row.kind == DriveKind::File
                            || options
                                .folder_wanted(&top_key(&row.zone_name, &row.doc), row.birth_ms)
                    } else {
                        top_selected[i]
                    };
                    top_selected[c] = wanted_top;
                    let excluded = options.excluded(&display(row));
                    let too_big = row.kind == DriveKind::File
                        && options.max_file_bytes.is_some_and(|m| {
                            row.size.is_some_and(|s| u64::try_from(s).unwrap_or(0) > m)
                        });
                    selected[c] = wanted_top && selected[i] && !excluded && !too_big;
                    stack.push(c);
                }
            }
        }
    }

    // Renames on disk, shallowest first; what a folder's rename carried
    // along is followed.
    let mut moves: Vec<(usize, String, String)> = Vec::new();
    for &i in &order {
        let row = nodes[i].row;
        if let (Some(old), Some(new)) = (&row.local_path, &path[i])
            && old != new
        {
            moves.push((i, old.clone(), new.clone()));
        }
    }
    moves.sort_by_key(|(_, old, _)| old.matches('/').count());
    let mut rewrites: Vec<(String, String)> = Vec::new();
    let mut moved = 0u64;
    let mut kept_old: HashSet<usize> = HashSet::new();
    for (i, old, new) in &moves {
        let mut current = old.clone();
        for (from, to) in &rewrites {
            if let Some(rest) = current.strip_prefix(&format!("{from}/")) {
                current = format!("{to}/{rest}");
            }
        }
        if &current == new {
            continue;
        }
        match rename(root, &current, new) {
            Ok(true) => {
                moved += 1;
                rewrites.push((old.clone(), new.clone()));
            }
            Ok(false) => {
                // Nothing on disk there (not downloaded yet): only the
                // record changes. A folder's children follow by path.
                rewrites.push((old.clone(), new.clone()));
            }
            Err(e) => {
                tracing::warn!(error = %e, "an item renamed in iCloud keeps its old name on disk");
                kept_old.insert(*i);
                rewrites.push((old.clone(), current.clone()));
            }
        }
    }

    let mut changes = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        let row = n.row;
        let mut new_path = if in_tree[i] {
            path[i].clone()
        } else {
            row.local_path.clone()
        };
        if kept_old.contains(&i) {
            new_path = row.local_path.clone();
        }
        let path_changed = new_path != row.local_path;
        let flags_changed = in_tree[i] != row.in_tree || selected[i] != row.selected;
        // Inherited from a folder above, or no longer.
        let icloud = if !in_tree[i] {
            None
        } else if own(row) == IcloudState::Present && effective[i].0 != IcloudState::Present {
            let want = (effective[i].0, true, effective[i].1);
            (row.icloud_state != want.0 || !row.icloud_inherited || row.left_icloud_at != want.2)
                .then_some(want)
        } else if row.icloud_inherited {
            Some((IcloudState::Present, false, None))
        } else {
            None
        };
        if !path_changed && !flags_changed && icloud.is_none() {
            continue;
        }
        // Moved itself: its own name changed, or its parent's path did not.
        let moved_from = match (&row.local_path, &new_path) {
            (Some(old), Some(new)) if old != new => {
                let own_name = old.rsplit('/').next() != new.rsplit('/').next();
                let parent_moved = n.parent.is_some_and(|p| {
                    nodes[p].row.local_path.is_some() && nodes[p].row.local_path != path[p]
                });
                (own_name || !parent_moved).then(|| old.clone())
            }
            _ => None,
        };
        changes.push(DriveLayout {
            item: row.id,
            local_path: new_path,
            in_tree: in_tree[i],
            selected: selected[i],
            search_path: search[i].clone(),
            moved_from: moved_from.filter(|_| row.area != Area::Trash),
            icloud,
        });
    }
    Ok(Plan { changes, moved })
}

/// The item's name as the Files app shows it.
fn display(row: &DriveTreeRow) -> String {
    if row.zone_name != CLOUD_DOCS_ZONE && row.doc == APP_DOCUMENTS_DOC {
        return row
            .app_name
            .clone()
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| row.zone_name.clone());
    }
    row.display_name()
}

/// One path component for the item.
fn component(row: &DriveTreeRow) -> String {
    let name = display(row);
    if row.kind == DriveKind::File {
        sanitize_file_name(&name)
    } else {
        sanitize_component(&name)
    }
}

/// Renames `from` to `to` under `root` without replacing anything.
/// `Ok(false)` when there is nothing at `from`.
fn rename(root: &Path, from: &str, to: &str) -> std::io::Result<bool> {
    let src = match fsx::check_no_links(root, from) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let dst = fsx::join_relative(root, to)?;
    if fsx::exists(&dst)? {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "the new name is taken on disk",
        ));
    }
    if let Some(parent) = Path::new(to).parent()
        && !parent.as_os_str().is_empty()
    {
        fsx::ensure_dir(root, parent)?;
    }
    std::fs::rename(&src, &dst)?;
    if let Some(p) = src.parent() {
        fsx::prune_empty_dirs(root, p);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob_match("*.tmp", "a.TMP"));
        assert!(glob_match("cache*", "Caches"));
        assert!(glob_match("*", "x"));
        assert!(!glob_match("*.tmp", "a.txt"));
        assert!(glob_match("a*b*c", "aXXbYYc"));
    }

    #[test]
    fn choices_of_top_level_folders() {
        let o = FilesOptions {
            folders: Some(vec!["d:A".into()]),
            chosen_at: Some(1_000),
            new_folders: true,
            ..FilesOptions::default()
        };
        assert!(o.folder_wanted("d:A", Some(500)));
        assert!(!o.folder_wanted("d:B", Some(500)));
        assert!(!o.folder_wanted("d:B", None), "unknown age: not new");
        assert!(o.folder_wanted("d:C", Some(2_000)), "new since the choice");
        let o = FilesOptions {
            new_folders: false,
            ..o
        };
        assert!(!o.folder_wanted("d:C", Some(2_000)));
        assert_eq!(
            top_key("com.apple.Pages", "documents"),
            "app:com.apple.Pages"
        );
    }
}
