//! Moving items to iCloud's Recently Deleted: the only write this crate
//! makes to iCloud, and the same change as deleting them in the Photos
//! app. Nothing here deletes for good or empties Recently Deleted.
//!
//! The request is the one icloudpd sends to delete a photo (`delete_photo`
//! in `src/icloudpd/base.py`, MIT License, Copyright (c) 2016 Nathan
//! Broadbent) and pyicloud's `PhotoAsset.delete` (MIT License): a
//! `records/modify` with one `update` per `CPLAsset` that sets only
//! `isDeleted` to 1, each with the asset's own current `recordChangeTag`,
//! `atomic: true`, and the zone. The master (`CPLMaster`) is not touched.
//!
//! The answer to this request has not been seen on a real account yet:
//! its shape (each record back with the field asked for, a refusal as a
//! record with `serverErrorCode`, an atomic failure as `ATOMIC_ERROR` on
//! the others) follows CloudKit's conventions and the two projects above.
//! What was seen (2026-11-27) is a deletion made on an Apple device: the
//! asset gets `isDeleted` 1, `isExpunged` 0, `trashReason` 1 and
//! `dateExpunged` (30 days after the change), and its master shows
//! `isDeleted` and the same `dateExpunged` while its `modified` time stays
//! as it was, which suggests iCloud derives them from the asset.

use std::collections::HashSet;
use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};

use super::client::{Database, PhotosClient};
use super::error::PhotosError;
use super::wire::{Record, ZoneId};

/// The most records one request may carry.
pub const MAX_PER_REQUEST: usize = 200;

/// One item to move: its asset record and the change tag it has now (from
/// a lookup just before). A stale tag makes iCloud refuse the record.
#[derive(Clone, PartialEq, Eq)]
pub struct TrashTarget {
    pub record_name: String,
    pub change_tag: String,
}

impl fmt::Debug for TrashTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TrashTarget")
            .field(
                "record_name",
                &format_args!("<{} bytes>", self.record_name.len()),
            )
            .finish_non_exhaustive()
    }
}

/// What iCloud answered for one record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrashOutcome {
    /// Changed. `is_deleted` is what the record says now (`isDeleted`, the
    /// one field asked back); `change_tag` its new tag.
    Changed {
        is_deleted: Option<i64>,
        change_tag: Option<String>,
    },
    /// Refused: CloudKit's code (`CONFLICT` for a stale tag, `NOT_FOUND`,
    /// `ATOMIC_ERROR` when another record of the request failed,
    /// `TRY_AGAIN_LATER`, …).
    Refused {
        code: String,
        reason: Option<String>,
    },
}

#[derive(Deserialize)]
struct ModifyResponse {
    #[serde(default)]
    records: Vec<Record>,
}

/// The body of the request, exactly as sent.
pub fn modify_body(zone: &ZoneId, targets: &[TrashTarget]) -> Value {
    let operations: Vec<Value> = targets
        .iter()
        .map(|t| {
            json!({
                "operationType": "update",
                "record": {
                    "fields": {"isDeleted": {"value": 1}},
                    "recordChangeTag": t.change_tag,
                    "recordName": t.record_name,
                    "recordType": "CPLAsset",
                },
            })
        })
        .collect();
    json!({
        "atomic": true,
        "desiredKeys": ["isDeleted"],
        "operations": operations,
        "zoneID": zone,
    })
}

fn check_targets(targets: &[TrashTarget]) -> Result<(), PhotosError> {
    let bad = |detail: &str| PhotosError::Protocol {
        step: "records/modify",
        detail: detail.to_owned(),
    };
    if targets.is_empty() {
        return Err(bad("nothing to move"));
    }
    if targets.len() > MAX_PER_REQUEST {
        return Err(bad("too many records for one request"));
    }
    let mut seen = HashSet::new();
    for t in targets {
        if t.record_name.is_empty() || t.change_tag.is_empty() {
            return Err(bad("a record without its name or change tag"));
        }
        if !seen.insert(t.record_name.as_str()) {
            return Err(bad("the same record twice"));
        }
    }
    Ok(())
}

/// Reads the answer: one entry per record sent, in the order sent. An
/// answer that names other records, or not each of them once, is an error.
pub fn read_answer(
    targets: &[TrashTarget],
    records: Vec<Record>,
) -> Result<Vec<(String, TrashOutcome)>, PhotosError> {
    let mismatch = || PhotosError::Protocol {
        step: "records/modify",
        detail: "the answer does not name each record sent once".into(),
    };
    if records.len() != targets.len() {
        return Err(mismatch());
    }
    let mut out = Vec::with_capacity(targets.len());
    for t in targets {
        let mut found = records.iter().filter(|r| r.record_name == t.record_name);
        let (Some(r), None) = (found.next(), found.next()) else {
            return Err(mismatch());
        };
        let outcome = match &r.server_error_code {
            Some(code) => TrashOutcome::Refused {
                code: code.clone(),
                reason: r.reason.clone(),
            },
            None => TrashOutcome::Changed {
                is_deleted: r.int("isDeleted"),
                change_tag: r.record_change_tag.clone(),
            },
        };
        out.push((t.record_name.clone(), outcome));
    }
    Ok(out)
}

impl PhotosClient {
    /// `records/modify`: moves the assets to Recently Deleted (sets their
    /// `isDeleted`). One request, never retried here; up to
    /// [`MAX_PER_REQUEST`] records, each named once with its current
    /// change tag. With `atomic`, iCloud takes all or none of them.
    ///
    /// An error after the request went out (a timeout, an answer that
    /// cannot be read) leaves it unknown whether iCloud took it: look the
    /// records up before anything else.
    pub async fn move_to_recently_deleted(
        &self,
        db: Database,
        zone: &ZoneId,
        targets: &[TrashTarget],
    ) -> Result<Vec<(String, TrashOutcome)>, PhotosError> {
        check_targets(targets)?;
        let body = modify_body(zone, targets);
        let resp: ModifyResponse = self
            .post("records/modify", db, "records/modify", &body)
            .await?;
        read_answer(targets, resp.records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(n: &str) -> TrashTarget {
        TrashTarget {
            record_name: n.into(),
            change_tag: format!("tag-{n}"),
        }
    }

    #[test]
    fn the_body_sets_only_is_deleted_on_the_assets() {
        let zone = ZoneId {
            zone_name: "PrimarySync".into(),
            owner_record_name: Some("_abc".into()),
            zone_type: Some("REGULAR_CUSTOM_ZONE".into()),
        };
        let body = modify_body(&zone, &[target("A")]);
        assert_eq!(
            body,
            json!({
                "atomic": true,
                "desiredKeys": ["isDeleted"],
                "operations": [{
                    "operationType": "update",
                    "record": {
                        "fields": {"isDeleted": {"value": 1}},
                        "recordChangeTag": "tag-A",
                        "recordName": "A",
                        "recordType": "CPLAsset",
                    },
                }],
                "zoneID": {"zoneName": "PrimarySync", "ownerRecordName": "_abc",
                           "zoneType": "REGULAR_CUSTOM_ZONE"},
            })
        );
    }

    #[test]
    fn refuses_bad_requests_before_sending() {
        assert!(check_targets(&[]).is_err());
        assert!(check_targets(&[target("A"), target("A")]).is_err());
        let mut t = target("A");
        t.change_tag.clear();
        assert!(check_targets(&[t]).is_err());
        let many: Vec<TrashTarget> = (0..=MAX_PER_REQUEST)
            .map(|n| target(&n.to_string()))
            .collect();
        assert!(check_targets(&many).is_err());
        assert!(check_targets(&many[..MAX_PER_REQUEST]).is_ok());
    }

    #[test]
    fn reads_each_record_of_the_answer() {
        let records: Vec<Record> = serde_json::from_value(json!([
            {"recordName": "B", "serverErrorCode": "CONFLICT", "reason": "oplock"},
            {"recordName": "A", "recordType": "CPLAsset", "recordChangeTag": "n2",
             "fields": {"isDeleted": {"value": 1, "type": "INT64"}}},
        ]))
        .unwrap();
        let got = read_answer(&[target("A"), target("B")], records).unwrap();
        assert_eq!(
            got,
            vec![
                (
                    "A".to_owned(),
                    TrashOutcome::Changed {
                        is_deleted: Some(1),
                        change_tag: Some("n2".into())
                    }
                ),
                (
                    "B".to_owned(),
                    TrashOutcome::Refused {
                        code: "CONFLICT".into(),
                        reason: Some("oplock".into())
                    }
                ),
            ]
        );
        // Another record, one missing, or one twice: not trusted.
        let other: Vec<Record> =
            serde_json::from_value(json!([{"recordName": "C", "recordChangeTag": "x"}])).unwrap();
        assert!(read_answer(&[target("A")], other).is_err());
        let twice: Vec<Record> = serde_json::from_value(json!([
            {"recordName": "A", "recordChangeTag": "x"},
            {"recordName": "A", "recordChangeTag": "y"},
        ]))
        .unwrap();
        assert!(read_answer(&[target("A"), target("B")], twice).is_err());
        assert!(read_answer(&[target("A")], Vec::new()).is_err());
    }
}
