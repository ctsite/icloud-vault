//! A breadth-first walk of iCloud Drive's folders with
//! `retrieveItemDetailsInFolders`, several folders per request.
//!
//! A walk can skip folders whose etag it already knows. That is only sound
//! if a folder's etag changes whenever anything below it changes: its
//! `directory` record carries recursive counts (`countMetrics`), and on a
//! real account a folder's tag was newer than its children's, but this has
//! not been seen happen yet (2026-11).

use std::collections::{HashMap, HashSet, VecDeque};

use super::client::{DriveClient, FolderRequest};
use super::error::DriveError;
use super::items::{DriveItem, Listing};

/// One item met on a walk.
#[derive(Debug, Clone)]
pub struct Walked {
    /// 1 for the children of a root.
    pub depth: u32,
    /// The `drivewsid` of the folder it was listed in.
    pub listed_in: String,
    pub item: DriveItem,
    /// A folder the walk did not enter because its etag is the known one.
    pub unchanged: bool,
}

/// What one request of a walk brought.
#[derive(Debug, Clone, Default)]
pub struct WalkPage {
    pub items: Vec<Walked>,
    /// The folders asked for that were not there (`ID_INVALID`), for example
    /// because they were deleted after their parent was listed.
    pub missing: Vec<String>,
    /// The folders themselves as listed (without children).
    pub folders: Vec<DriveItem>,
}

/// The state of a walk.
#[derive(Debug)]
pub struct TreeWalk {
    queue: VecDeque<(FolderRequest, u32)>,
    batch: usize,
    seen: HashSet<String>,
    known: HashMap<String, String>,
    requests: u64,
}

impl TreeWalk {
    /// A walk from these folders (for example [`super::ROOT_ID`]).
    pub fn new(roots: impl IntoIterator<Item = FolderRequest>) -> Self {
        let mut seen = HashSet::new();
        let queue = roots
            .into_iter()
            .filter(|r| seen.insert(r.drivewsid.clone()))
            .map(|r| (r, 0))
            .collect();
        Self {
            queue,
            batch: 1,
            seen,
            known: HashMap::new(),
            requests: 0,
        }
    }

    /// Folders per request (Apple answered two in one; the default is one).
    pub fn with_batch(mut self, batch: usize) -> Self {
        self.batch = batch.max(1);
        self
    }

    /// Folder etags from an earlier walk: a folder met with the same etag is
    /// reported as `unchanged` and not entered.
    pub fn skipping_unchanged(mut self, known: HashMap<String, String>) -> Self {
        self.known = known;
        self
    }

    /// The folders the next request should list, or `None` when done.
    pub fn next_batch(&self) -> Option<Vec<FolderRequest>> {
        if self.queue.is_empty() {
            return None;
        }
        Some(
            self.queue
                .iter()
                .take(self.batch)
                .map(|(f, _)| f.clone())
                .collect(),
        )
    }

    /// Takes in the answer to [`Self::next_batch`].
    pub fn apply(&mut self, listings: Vec<Listing>) -> Result<WalkPage, DriveError> {
        let n = self.batch.min(self.queue.len());
        if listings.len() != n {
            return Err(DriveError::Protocol {
                step: "folders",
                detail: format!("expected {n} listings, got {}", listings.len()),
            });
        }
        let asked: Vec<(FolderRequest, u32)> = self.queue.drain(..n).collect();
        self.requests += 1;
        let mut page = WalkPage::default();
        for ((req, depth), listing) in asked.into_iter().zip(listings) {
            if listing.asked != req.drivewsid {
                return Err(DriveError::Protocol {
                    step: "folders",
                    detail: "a listing for another folder".into(),
                });
            }
            if !listing.found() {
                page.missing.push(req.drivewsid);
                continue;
            }
            for item in listing.children {
                let mut unchanged = false;
                if item.is_folder() && !item.drivewsid.is_empty() {
                    unchanged = item
                        .etag
                        .as_ref()
                        .is_some_and(|e| self.known.get(&item.drivewsid) == Some(e));
                    if !unchanged && self.seen.insert(item.drivewsid.clone()) {
                        self.queue.push_back((item.folder_request(), depth + 1));
                    }
                }
                page.items.push(Walked {
                    depth: depth + 1,
                    listed_in: req.drivewsid.clone(),
                    item,
                    unchanged,
                });
            }
            page.folders.push(listing.folder);
        }
        Ok(page)
    }

    pub fn is_done(&self) -> bool {
        self.queue.is_empty()
    }

    /// Listing requests so far.
    pub fn requests(&self) -> u64 {
        self.requests
    }

    /// Folders still to list.
    pub fn pending(&self) -> usize {
        self.queue.len()
    }
}

impl DriveClient {
    /// Lists the next folders of `walk`; `None` once it is done.
    pub async fn next_folders(&self, walk: &mut TreeWalk) -> Result<Option<WalkPage>, DriveError> {
        let Some(batch) = walk.next_batch() else {
            return Ok(None);
        };
        let listings = self.folders(&batch).await?;
        walk.apply(listings).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn folder(id: &str, etag: &str) -> Value {
        json!({"drivewsid": id, "type": "FOLDER", "etag": etag, "name": "f", "zone": "com.apple.CloudDocs"})
    }

    fn file(id: &str) -> Value {
        json!({"drivewsid": id, "type": "FILE", "etag": "1::2", "name": "f", "size": 3})
    }

    fn listing(asked: &str, items: Vec<Value>) -> Listing {
        Listing::from_value(
            asked.into(),
            json!({"drivewsid": asked, "status": "OK", "type": "FOLDER", "items": items}),
        )
    }

    #[test]
    fn walks_breadth_first_in_batches() {
        let mut walk = TreeWalk::new([FolderRequest::new("FOLDER::z::root")]).with_batch(2);
        assert_eq!(walk.next_batch().unwrap().len(), 1);
        let page = walk
            .apply(vec![listing(
                "FOLDER::z::root",
                vec![
                    folder("FOLDER::z::a", "1"),
                    folder("FOLDER::z::b", "2"),
                    file("FILE::z::c"),
                ],
            )])
            .unwrap();
        assert_eq!(page.items.len(), 3);
        assert!(page.items.iter().all(|w| w.depth == 1 && !w.unchanged));
        let next = walk.next_batch().unwrap();
        assert_eq!(
            next.iter()
                .map(|f| f.drivewsid.as_str())
                .collect::<Vec<_>>(),
            ["FOLDER::z::a", "FOLDER::z::b"]
        );
        let missing = Listing::from_value(
            "FOLDER::z::b".into(),
            json!({"items": [], "numberOfItems": 0, "status": "ID_INVALID"}),
        );
        let page = walk
            .apply(vec![
                listing("FOLDER::z::a", vec![file("FILE::z::d")]),
                missing,
            ])
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].depth, 2);
        assert_eq!(page.items[0].listed_in, "FOLDER::z::a");
        assert_eq!(page.missing, ["FOLDER::z::b"]);
        assert!(walk.is_done());
        assert_eq!(walk.requests(), 2);
    }

    #[test]
    fn skips_folders_with_known_etags() {
        let known = HashMap::from([("FOLDER::z::a".to_owned(), "1".to_owned())]);
        let mut walk =
            TreeWalk::new([FolderRequest::new("FOLDER::z::root")]).skipping_unchanged(known);
        let page = walk
            .apply(vec![listing(
                "FOLDER::z::root",
                vec![folder("FOLDER::z::a", "1"), folder("FOLDER::z::b", "2")],
            )])
            .unwrap();
        assert!(page.items[0].unchanged);
        assert!(!page.items[1].unchanged);
        assert_eq!(walk.pending(), 1);
        assert_eq!(walk.next_batch().unwrap()[0].drivewsid, "FOLDER::z::b");
    }

    #[test]
    fn refuses_answers_that_do_not_fit() {
        let mut walk = TreeWalk::new([FolderRequest::new("FOLDER::z::root")]);
        assert!(walk.apply(vec![]).is_err());
        let mut walk = TreeWalk::new([FolderRequest::new("FOLDER::z::root")]);
        assert!(
            walk.apply(vec![listing("FOLDER::z::other", vec![])])
                .is_err()
        );
    }

    #[test]
    fn enters_each_folder_once() {
        let mut walk = TreeWalk::new([
            FolderRequest::new("FOLDER::z::root"),
            FolderRequest::new("FOLDER::z::root"),
        ]);
        assert_eq!(walk.pending(), 1);
        walk.apply(vec![listing(
            "FOLDER::z::root",
            vec![folder("FOLDER::z::root", "9")],
        )])
        .unwrap();
        assert!(walk.is_done());
    }
}
