//! Paging through `changes/zone` and `records/query`.
//!
//! Both cursors are plain state machines: they build the next request and
//! digest the response, so the paging rules can be tested without a server.
//! [`super::PhotosClient::next_changes`] and [`super::PhotosClient::next_page`]
//! drive them over HTTP.

use super::client::MAX_CHANGES_PAGE;
use super::error::PhotosError;
use super::wire::{
    QueryRequest, QueryResponse, Record, SyncToken, ZoneChanges, ZoneChangesQuery, ZoneId,
};

/// How many empty pages in a row with an unchanged token are tolerated
/// before the walk is considered stuck. Apple does return long runs of empty
/// pages, but each of them advances the token.
const MAX_STUCK_PAGES: u32 = 3;

/// Walks a zone's changes after a sync token (or its whole history without
/// one) with `changes/zone`.
///
/// Apple returns at most 200 records per page, sometimes empty pages with
/// `moreComing`, and a new token with every page. The walk ends when a page
/// says no more are coming; the token at that point is the caught-up
/// position to store. Any intermediate token is also a valid place to
/// resume from, so a caller may persist [`ZoneCursor::token`] after each
/// processed page.
#[derive(Debug, Clone)]
pub struct ZoneCursor {
    zone: ZoneId,
    token: Option<SyncToken>,
    more_coming: bool,
    results_limit: u32,
    desired_keys: Option<Vec<String>>,
    pages: u64,
    records: u64,
    stuck: u32,
}

impl ZoneCursor {
    /// Starts after `token`, or at the beginning of the zone's history. An
    /// empty token is not a position (Apple answers it with an internal
    /// error) and counts as none.
    pub fn new(zone: ZoneId, token: Option<SyncToken>) -> Self {
        Self {
            zone,
            token: token.filter(|t| !t.as_str().is_empty()),
            more_coming: true,
            results_limit: MAX_CHANGES_PAGE,
            desired_keys: None,
            pages: 0,
            records: 0,
            stuck: 0,
        }
    }

    pub fn with_results_limit(mut self, limit: u32) -> Self {
        self.results_limit = limit.clamp(1, MAX_CHANGES_PAGE);
        self
    }

    /// Restricts the fields returned. By default every field comes back.
    pub fn with_desired_keys(mut self, keys: Vec<String>) -> Self {
        self.desired_keys = Some(keys);
        self
    }

    /// The request for the next page, or `None` once caught up.
    pub fn next_query(&self) -> Option<ZoneChangesQuery> {
        self.more_coming.then(|| ZoneChangesQuery {
            zone_id: self.zone.clone(),
            sync_token: self.token.clone(),
            results_limit: Some(self.results_limit),
            desired_keys: self.desired_keys.clone(),
        })
    }

    /// Takes in one page and returns its records.
    pub fn apply(&mut self, page: ZoneChanges) -> Result<Vec<Record>, PhotosError> {
        let protocol = |detail: &str| PhotosError::Protocol {
            step: "changes/zone",
            detail: detail.into(),
        };
        if !self.more_coming {
            return Err(protocol("the walk is already complete"));
        }
        if page.zone_id.zone_name != self.zone.zone_name {
            return Err(protocol("the page is for another zone"));
        }
        let token = page
            .sync_token
            .ok_or_else(|| protocol("the page has no sync token"))?;
        if page.more_coming && page.records.is_empty() && self.token.as_ref() == Some(&token) {
            self.stuck += 1;
            if self.stuck >= MAX_STUCK_PAGES {
                return Err(protocol("the token does not advance"));
            }
        } else {
            self.stuck = 0;
        }
        self.token = Some(token);
        self.more_coming = page.more_coming;
        self.pages += 1;
        self.records += page.records.len() as u64;
        Ok(page.records)
    }

    pub fn zone(&self) -> &ZoneId {
        &self.zone
    }

    /// The position after the last page taken in.
    pub fn token(&self) -> Option<&SyncToken> {
        self.token.as_ref()
    }

    /// Whether the last page said that nothing more is coming.
    pub fn is_caught_up(&self) -> bool {
        !self.more_coming
    }

    pub fn pages(&self) -> u64 {
        self.pages
    }

    pub fn records(&self) -> u64 {
        self.records
    }
}

/// Pages through a `records/query` with its `continuationMarker`.
#[derive(Debug, Clone)]
pub struct QueryCursor {
    request: QueryRequest,
    done: bool,
    sync_token: Option<SyncToken>,
    pages: u64,
}

impl QueryCursor {
    pub fn new(mut request: QueryRequest) -> Self {
        request.continuation_marker = None;
        Self {
            request,
            done: false,
            sync_token: None,
            pages: 0,
        }
    }

    /// The request for the next page, or `None` when the query is done.
    pub fn next_request(&self) -> Option<&QueryRequest> {
        (!self.done).then_some(&self.request)
    }

    /// Takes in one page and returns its records.
    pub fn apply(&mut self, page: QueryResponse) -> Result<Vec<Record>, PhotosError> {
        if self.done {
            return Err(PhotosError::Protocol {
                step: "records/query",
                detail: "the query is already complete".into(),
            });
        }
        if page.continuation_marker.is_some()
            && page.continuation_marker == self.request.continuation_marker
        {
            return Err(PhotosError::Protocol {
                step: "records/query",
                detail: "the continuation marker does not advance".into(),
            });
        }
        if page.sync_token.is_some() {
            self.sync_token = page.sync_token;
        }
        self.done = page.continuation_marker.is_none();
        self.request.continuation_marker = page.continuation_marker;
        self.pages += 1;
        Ok(page.records)
    }

    /// The zone's sync token as of the query, if Apple sent one. It can
    /// seed a later [`ZoneCursor`].
    pub fn sync_token(&self) -> Option<&SyncToken> {
        self.sync_token.as_ref()
    }

    pub fn is_done(&self) -> bool {
        self.done
    }

    pub fn pages(&self) -> u64 {
        self.pages
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn page(zone: &str, token: Option<&str>, more: bool, n: usize) -> ZoneChanges {
        let records: Vec<_> = (0..n)
            .map(|i| json!({"recordName": format!("r{i}"), "recordType": "CPLAsset", "fields": {}}))
            .collect();
        serde_json::from_value(json!({
            "zoneID": {"zoneName": zone},
            "syncToken": token,
            "moreComing": more,
            "records": records,
        }))
        .unwrap()
    }

    #[test]
    fn walks_until_caught_up() {
        let mut c = ZoneCursor::new(ZoneId::primary(), None);
        let q = c.next_query().unwrap();
        assert!(q.sync_token.is_none());
        let body = serde_json::to_value(&q).unwrap();
        assert!(
            body.get("syncToken").is_none(),
            "no token means the field is absent"
        );
        assert_eq!(body["resultsLimit"], 200);

        assert_eq!(
            c.apply(page("PrimarySync", Some("t1"), true, 0))
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            c.apply(page("PrimarySync", Some("t2"), true, 200))
                .unwrap()
                .len(),
            200
        );
        assert_eq!(c.next_query().unwrap().sync_token.unwrap().as_str(), "t2");
        assert_eq!(
            c.apply(page("PrimarySync", Some("t3"), false, 5))
                .unwrap()
                .len(),
            5
        );
        assert!(c.is_caught_up());
        assert!(c.next_query().is_none());
        assert_eq!(c.token().unwrap().as_str(), "t3");
        assert_eq!((c.pages(), c.records()), (3, 205));
        assert!(c.apply(page("PrimarySync", Some("t3"), false, 0)).is_err());
    }

    #[test]
    fn resumes_from_a_stored_token() {
        let c = ZoneCursor::new(ZoneId::primary(), Some(SyncToken::new("saved")));
        let body = serde_json::to_value(c.next_query().unwrap()).unwrap();
        assert_eq!(body["syncToken"], "saved");
        assert_eq!(body["zoneID"]["zoneName"], "PrimarySync");
    }

    #[test]
    fn treats_an_empty_token_as_none() {
        let c = ZoneCursor::new(ZoneId::primary(), Some(SyncToken::new("")));
        assert!(c.next_query().unwrap().sync_token.is_none());
    }

    #[test]
    fn rejects_pages_that_do_not_fit() {
        let mut c = ZoneCursor::new(ZoneId::primary(), None);
        assert!(c.apply(page("SharedSync-X", Some("t1"), true, 1)).is_err());
        assert!(c.apply(page("PrimarySync", None, true, 1)).is_err());
    }

    #[test]
    fn detects_a_token_that_does_not_advance() {
        let mut c = ZoneCursor::new(ZoneId::primary(), Some(SyncToken::new("same")));
        c.apply(page("PrimarySync", Some("same"), true, 0)).unwrap();
        c.apply(page("PrimarySync", Some("same"), true, 0)).unwrap();
        assert!(c.apply(page("PrimarySync", Some("same"), true, 0)).is_err());
    }

    #[test]
    fn caps_the_page_size() {
        let c = ZoneCursor::new(ZoneId::primary(), None).with_results_limit(1000);
        assert_eq!(c.next_query().unwrap().results_limit, Some(200));
    }

    fn query_page(marker: Option<&str>, token: Option<&str>) -> QueryResponse {
        serde_json::from_value(json!({
            "records": [{"recordName": "a", "recordType": "CPLAsset", "fields": {}}],
            "continuationMarker": marker,
            "syncToken": token,
        }))
        .unwrap()
    }

    #[test]
    fn follows_continuation_markers() {
        let mut c = QueryCursor::new(QueryRequest::new(
            ZoneId::primary(),
            "CPLAlbumByPositionLive",
        ));
        assert!(c.next_request().unwrap().continuation_marker.is_none());
        c.apply(query_page(Some("m1"), Some("z1"))).unwrap();
        assert_eq!(
            c.next_request().unwrap().continuation_marker.as_deref(),
            Some("m1")
        );
        assert!(c.apply(query_page(Some("m1"), None)).is_err());
    }

    #[test]
    fn ends_without_a_marker() {
        let mut c = QueryCursor::new(QueryRequest::new(
            ZoneId::primary(),
            "CPLAlbumByPositionLive",
        ));
        c.apply(query_page(Some("m1"), Some("z1"))).unwrap();
        c.apply(query_page(None, None)).unwrap();
        assert!(c.is_done());
        assert!(c.next_request().is_none());
        assert_eq!(c.sync_token().unwrap().as_str(), "z1");
        assert_eq!(c.pages(), 2);
    }
}
