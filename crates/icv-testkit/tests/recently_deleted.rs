//! The client's one write against the fake: moving assets to Recently
//! Deleted, what a stale tag or a missing record does to an atomic
//! request, and that the fake refuses any other write.

use icv_icloud::photos::{Database, TrashOutcome, TrashTarget, ZoneId};
use icv_icloud::{AuthClient, SessionState};
use icv_testkit::{Fake, ItemState, NewItem};
use serde_json::json;

async fn client(fake: &Fake) -> icv_icloud::photos::PhotosClient {
    let mut auth = AuthClient::new(fake.realm(), SessionState::new()).unwrap();
    let login = auth.validate().await.unwrap().unwrap();
    auth.photos_client(&login).unwrap()
}

fn target(fake: &Fake, asset: &str) -> TrashTarget {
    TrashTarget {
        record_name: asset.to_owned(),
        change_tag: format!("a{}", fake.item(asset).asset_tag),
    }
}

#[tokio::test]
async fn moves_assets_and_nothing_else() {
    let fake = Fake::start();
    let a = fake.add(1, NewItem::photo(1));
    let b = fake.add(2, NewItem::photo(2));
    let c = fake.add(3, NewItem::photo(3));
    let photos = client(&fake).await;
    let zone = ZoneId::primary();

    // A stale tag fails the whole atomic request.
    let mut stale = target(&fake, &b);
    stale.change_tag = "a0".into();
    let got = photos
        .move_to_recently_deleted(Database::Private, &zone, &[target(&fake, &a), stale])
        .await
        .unwrap();
    assert!(matches!(&got[0].1, TrashOutcome::Refused { code, .. } if code == "ATOMIC_ERROR"));
    assert!(matches!(&got[1].1, TrashOutcome::Refused { code, .. } if code == "CONFLICT"));
    assert_eq!(fake.item(&a).state, ItemState::Live);
    assert_eq!(fake.moved(), 0);

    // With current tags both move; the master follows.
    let got = photos
        .move_to_recently_deleted(
            Database::Private,
            &zone,
            &[target(&fake, &a), target(&fake, &b)],
        )
        .await
        .unwrap();
    for (_, o) in &got {
        assert!(
            matches!(
                o,
                TrashOutcome::Changed {
                    is_deleted: Some(1),
                    ..
                }
            ),
            "{o:?}"
        );
    }
    assert_eq!(fake.item(&a).state, ItemState::Trashed);
    assert_eq!(fake.item(&b).state, ItemState::Trashed);
    assert_eq!(fake.item(&c).state, ItemState::Live);
    assert_eq!(fake.moved(), 2);
    let sent = fake.modify_requests();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["atomic"], true);
    assert_eq!(
        sent[1]["operations"][0]["record"]["fields"],
        json!({"isDeleted": {"value": 1}})
    );
    // An unknown record.
    let got = photos
        .move_to_recently_deleted(
            Database::Private,
            &zone,
            &[TrashTarget {
                record_name: "NO-SUCH".into(),
                change_tag: "a1".into(),
            }],
        )
        .await
        .unwrap();
    assert!(matches!(&got[0].1, TrashOutcome::Refused { code, .. } if code == "NOT_FOUND"));
    assert_eq!(fake.forbidden_writes(), 0);
}

#[tokio::test]
async fn the_fake_refuses_every_other_write() {
    let fake = Fake::start();
    let a = fake.add(1, NewItem::photo(1));
    let tag = format!("a{}", fake.item(&a).asset_tag);
    let master = fake.item(&a).master;
    let url = format!(
        "{}/database/1/com.apple.photos.cloud/production/private/records/modify",
        fake.base()
    );
    let http = reqwest::Client::new();
    let op = |kind: &str, record_type: &str, fields: serde_json::Value, name: &str| {
        json!({"atomic": true, "zoneID": {"zoneName": "PrimarySync"},
               "operations": [{"operationType": kind, "record": {
                   "recordName": name, "recordType": record_type,
                   "recordChangeTag": tag, "fields": fields}}]})
    };
    for body in [
        op("delete", "CPLAsset", json!({}), &a),
        op("forceDelete", "CPLAsset", json!({}), &a),
        op(
            "update",
            "CPLAsset",
            json!({"isExpunged": {"value": 1}}),
            &a,
        ),
        op(
            "update",
            "CPLAsset",
            json!({"isDeleted": {"value": 1}, "isFavorite": {"value": 1}}),
            &a,
        ),
        op(
            "update",
            "CPLMaster",
            json!({"isDeleted": {"value": 1}}),
            &master,
        ),
        op("update", "CPLAsset", json!({"isDeleted": {"value": 0}}), &a),
        json!({"atomic": true, "zoneID": {"zoneName": "PrimarySync"}, "operations": []}),
    ] {
        let r = http.post(&url).body(body.to_string()).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 400, "{body}");
    }
    assert_eq!(fake.forbidden_writes(), 7);
    assert_eq!(fake.item(&a).state, ItemState::Live);
}
