//! The permission boundary: who sees which photos. Every read API of the
//! catalog is checked against a principal that must not see the object.

mod common;

use common::*;
use icv_catalog::time::now_ms;
use icv_catalog::*;
use serde_json::json;

/// Alice's account A and Bob's account B each get two photos, an album and
/// downloaded files.
fn populated() -> World {
    let w = world();
    let mut a = pair("a1", T0, "IMG_A1.HEIC");
    a.extend(pair("a2", T0 + DAY, "IMG_A2.HEIC"));
    a.push(RecordChange::Album(AlbumRecord {
        record_name: "album-a".into(),
        name: Some("Harbour trip".into()),
        kind: Some(0),
        ..AlbumRecord::default()
    }));
    a.push(RecordChange::Membership(MembershipRecord {
        record_name: "a1-IN-album-a".into(),
        album_record: "album-a".into(),
        asset_record: "a1".into(),
        position: Some(1),
        ..MembershipRecord::default()
    }));
    apply(&w.cat, w.lib_a, &a);
    let mut b = pair("b1", T0 + 2 * DAY, "IMG_B1.HEIC");
    if let RecordChange::Asset(x) = &mut b[0] {
        x.title = Some("Secret harbour".into());
    }
    b.push(RecordChange::Album(AlbumRecord {
        record_name: "album-b".into(),
        name: Some("Bravo album".into()),
        kind: Some(0),
        ..AlbumRecord::default()
    }));
    b.push(RecordChange::Membership(MembershipRecord {
        record_name: "b1-IN-album-b".into(),
        album_record: "album-b".into(),
        asset_record: "b1".into(),
        position: Some(1),
        is_key: true,
        ..MembershipRecord::default()
    }));
    apply(&w.cat, w.lib_b, &b);
    download_all(&w.cat, w.acc_a, None);
    download_all(&w.cat, w.acc_b, None);
    w
}

/// Every read about one asset, by id, as the viewer.
fn sees_asset(cat: &Catalog, v: &Viewer, asset: AssetId) -> bool {
    let r = cat.reader().unwrap();
    let detail = r.asset(v, asset).unwrap();
    let raw = r.asset_records(v, asset).unwrap();
    let ann = r.annotations(v, asset).unwrap();
    let orig = r.asset_file_of_kind(v, asset, FileKind::Original).unwrap();
    assert_eq!(detail.is_some(), raw.is_some());
    assert_eq!(detail.is_some(), ann.is_some());
    if detail.is_none() {
        assert!(orig.is_none());
    }
    detail.is_some()
}

fn b1_id(w: &World) -> AssetId {
    let bob = viewer(&w.cat, w.bob);
    asset_id(&w.cat, &bob, Area::Library, "b1").unwrap()
}

#[test]
fn users_see_only_their_own_accounts() {
    let w = populated();
    let alice = viewer(&w.cat, w.alice);
    let bob = viewer(&w.cat, w.bob);
    let r = w.cat.reader().unwrap();

    assert_eq!(
        timeline_ids(&w.cat, &alice, &AssetFilter::default()).len(),
        2
    );
    assert_eq!(timeline_ids(&w.cat, &bob, &AssetFilter::default()).len(), 1);
    let b1 = b1_id(&w);
    assert!(sees_asset(&w.cat, &bob, b1));
    assert!(!sees_asset(&w.cat, &alice, b1));

    // The file of Bob's photo, by id, through Bob's asset and through one
    // of Alice's.
    let bob_detail = r.asset(&bob, b1).unwrap().unwrap();
    let bob_file = bob_detail
        .files
        .iter()
        .find(|f| f.kind == FileKind::Original)
        .unwrap()
        .id;
    assert!(r.asset_file(&bob, b1, bob_file).unwrap().is_some());
    assert!(r.asset_file(&alice, b1, bob_file).unwrap().is_none());
    let a1 = asset_id(&w.cat, &alice, Area::Library, "a1").unwrap();
    assert!(r.asset_file(&alice, a1, bob_file).unwrap().is_none());

    // Search does not reach into Bob's titles.
    let found = |v: &Viewer, text: &str| {
        r.search(
            v,
            &SearchQuery {
                text: Some(text),
                ..SearchQuery::default()
            },
            None,
            50,
        )
        .unwrap()
        .items
        .len()
    };
    assert_eq!(found(&bob, "secret"), 1);
    assert_eq!(found(&alice, "secret"), 0);
    assert_eq!(found(&alice, "harbour"), 1); // her album name
    assert_eq!(found(&bob, "IMG_A1"), 0);

    // Albums.
    let alice_albums = r.albums(&alice, &Narrowing::default()).unwrap();
    assert_eq!(alice_albums.len(), 1);
    assert_eq!(alice_albums[0].name.as_deref(), Some("Harbour trip"));
    let bob_albums = r.albums(&bob, &Narrowing::default()).unwrap();
    let album_b = bob_albums[0].id;
    assert_eq!(bob_albums[0].cover, Some(b1));
    assert!(r.album(&alice, album_b).unwrap().is_none());
    assert!(r.album_assets(&alice, album_b, None, 10).unwrap().is_none());
    assert!(
        r.search(
            &alice,
            &SearchQuery {
                album: Some(album_b),
                ..SearchQuery::default()
            },
            None,
            10
        )
        .unwrap()
        .items
        .is_empty()
    );

    // Groups and counts.
    let buckets = r
        .timeline_buckets(&alice, &AssetFilter::default(), Granularity::Day)
        .unwrap();
    assert_eq!(buckets.iter().map(|b| b.count).sum::<i64>(), 2);
    assert_eq!(r.counts(&alice, &Narrowing::default()).unwrap().library, 2);

    // Asking for Bob's account explicitly gives nothing.
    let only_b = [w.acc_b];
    let narrowed = AssetFilter {
        narrowing: Narrowing {
            accounts: Some(&only_b),
            ..Narrowing::default()
        },
        ..AssetFilter::default()
    };
    assert!(timeline_ids(&w.cat, &alice, &narrowed).is_empty());
    assert_eq!(timeline_ids(&w.cat, &bob, &narrowed).len(), 1);

    // Events.
    let events = r.events(&alice, None, 100).unwrap();
    assert!(!events.is_empty());
    assert!(events.iter().all(|e| e.account == Some(w.acc_a)));

    // The account list.
    let accounts = r.visible_account_list(&alice).unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].role, Some(AccessRole::Owner));
}

#[test]
fn administrators_see_nothing_without_a_grant_of_their_own() {
    let w = populated();
    let admin = viewer(&w.cat, w.admin);
    let b1 = b1_id(&w);
    assert!(timeline_ids(&w.cat, &admin, &AssetFilter::default()).is_empty());
    assert!(!sees_asset(&w.cat, &admin, b1));
    assert!(
        w.cat
            .reader()
            .unwrap()
            .events(&admin, None, 100)
            .unwrap()
            .is_empty()
    );

    // They cannot give themselves access; the owner can, audited.
    assert!(matches!(
        w.cat.writer().unwrap().grant_access(
            &Actor::user(w.admin),
            w.acc_b,
            w.admin,
            AccessRole::Viewer,
            T0,
        ),
        Err(Error::Forbidden(_))
    ));
    assert!(!sees_asset(&w.cat, &admin, b1));
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.bob),
            w.acc_b,
            w.admin,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    assert!(sees_asset(&w.cat, &admin, b1));
    let log = w
        .cat
        .reader()
        .unwrap()
        .audit_log(&AuditFilter {
            account: Some(w.acc_b),
            actions: &[AuditAction::Exact("access.grant".into())],
            ..AuditFilter::default()
        })
        .unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].actor_user, Some(w.bob));
    assert_eq!(log[0].actor_name.as_deref(), Some("bob"));

    // And taking it back closes the door again for the same viewer value.
    w.cat
        .writer()
        .unwrap()
        .revoke_access(&Actor::user(w.admin), w.acc_b, w.admin, T0)
        .unwrap();
    assert!(!sees_asset(&w.cat, &admin, b1));
}

#[test]
fn shared_and_revoked_grants() {
    let w = populated();
    let alice = viewer(&w.cat, w.alice);
    let b1 = b1_id(&w);

    // Bob (the owner) lets Alice see his account.
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.bob),
            w.acc_b,
            w.alice,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    assert_eq!(
        timeline_ids(&w.cat, &alice, &AssetFilter::default()).len(),
        3
    );
    assert!(sees_asset(&w.cat, &alice, b1));

    // A viewer may not grant others, nor make anyone owner.
    let err = w
        .cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_b,
            w.alice,
            AccessRole::Owner,
            T0,
        )
        .unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)));
    let carol = user(&w.cat, "carol", Role::User);
    let err = w
        .cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_b,
            carol,
            AccessRole::Viewer,
            T0,
        )
        .unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)));

    // Revoked: the next read of the same viewer value no longer sees it.
    w.cat
        .writer()
        .unwrap()
        .revoke_access(&Actor::user(w.admin), w.acc_b, w.alice, T0)
        .unwrap();
    assert_eq!(
        timeline_ids(&w.cat, &alice, &AssetFilter::default()).len(),
        2
    );
    assert!(!sees_asset(&w.cat, &alice, b1));

    // The owner cannot be revoked; ownership moves instead.
    let err = w
        .cat
        .writer()
        .unwrap()
        .revoke_access(&Actor::user(w.admin), w.acc_b, w.bob, T0)
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)));
    let actions: Vec<String> = w
        .cat
        .reader()
        .unwrap()
        .audit_log(&AuditFilter {
            account: Some(w.acc_b),
            ..AuditFilter::default()
        })
        .unwrap()
        .into_iter()
        .map(|e| e.action)
        .collect();
    assert!(actions.contains(&"access.grant".to_string()));
    assert!(actions.contains(&"access.revoke".to_string()));
}

#[test]
fn disabled_users_and_ended_sessions_lose_access() {
    let w = populated();
    let alice = viewer(&w.cat, w.alice);
    let alice_session = session_viewer(&w.cat, w.alice, b"alice-cookie", false);
    w.cat
        .writer()
        .unwrap()
        .set_user_disabled(&Actor::user(w.admin), w.alice, true, T0)
        .unwrap();
    let r = w.cat.reader().unwrap();
    assert!(matches!(
        r.timeline(&alice, &AssetFilter::default(), None, 10),
        Err(Error::Unauthenticated)
    ));
    assert!(matches!(
        r.timeline(&alice_session, &AssetFilter::default(), None, 10),
        Err(Error::Unauthenticated)
    ));
    assert!(r.viewer_for_user(w.alice).unwrap().is_none());
    assert!(r.viewer_for_session(b"alice-cookie").unwrap().is_none());
    drop(r);

    // A session still waiting for the second factor grants nothing.
    let now = now_ms();
    w.cat
        .writer()
        .unwrap()
        .create_session(w.bob, b"half-way", true, now + HOUR, None, None, now)
        .unwrap();
    let r = w.cat.reader().unwrap();
    assert!(r.viewer_for_session(b"half-way").unwrap().is_none());
    assert!(
        r.session_by_token(b"half-way")
            .unwrap()
            .unwrap()
            .mfa_pending
    );
    // Nor does a session that does not exist.
    assert!(r.viewer_for_session(b"made-up").unwrap().is_none());
}

/// Alice's photos: one normal, one hidden, one hidden and in the vault's
/// trash, one in the vault's trash, one gone from iCloud (still in the
/// library: the NAS is the vault).
fn areas() -> World {
    let w = world();
    let mut changes = Vec::new();
    for (name, t) in [("n", 1), ("h", 2), ("ht", 3), ("t", 4), ("g", 5)] {
        let mut pair = pair(name, T0 + t * HOUR, &format!("{name}.HEIC"));
        if let RecordChange::Asset(a) = &mut pair[0] {
            a.title = Some(format!("lighthouse {name}"));
            a.hidden = name.starts_with('h');
        }
        changes.extend(pair);
    }
    changes.push(RecordChange::Album(AlbumRecord {
        record_name: "album".into(),
        name: Some("Coast".into()),
        kind: Some(0),
        ..AlbumRecord::default()
    }));
    for name in ["n", "h", "t"] {
        changes.push(RecordChange::Membership(MembershipRecord {
            record_name: format!("{name}-IN-album"),
            album_record: "album".into(),
            asset_record: name.into(),
            position: Some(1),
            is_key: name == "h",
            ..MembershipRecord::default()
        }));
    }
    apply(&w.cat, w.lib_a, &changes);
    apply(
        &w.cat,
        w.lib_a,
        &[RecordChange::Gone {
            record_name: "g".into(),
        }],
    );
    download_all(&w.cat, w.acc_a, None);
    let elevated = session_viewer(&w.cat, w.alice, b"fixture-cookie", true);
    let trash: Vec<AssetId> = [(Area::Hidden, "ht"), (Area::Library, "t")]
        .into_iter()
        .map(|(a, n)| asset_id(&w.cat, &elevated, a, n).unwrap())
        .collect();
    w.cat
        .writer()
        .unwrap()
        .trash_assets(
            &Actor::user(w.alice),
            w.acc_a,
            &trash,
            TrashReason::Removed,
            T0,
        )
        .unwrap();
    w
}

fn names(cat: &Catalog, v: &Viewer, filter: &AssetFilter<'_>) -> Vec<String> {
    let r = cat.reader().unwrap();
    let mut out: Vec<String> = timeline_ids(cat, v, filter)
        .into_iter()
        .map(|id| r.asset(v, id).unwrap().unwrap().record_name)
        .collect();
    out.sort();
    out
}

fn area(a: Area) -> AssetFilter<'static> {
    AssetFilter {
        area: Some(a),
        ..AssetFilter::default()
    }
}

#[test]
fn hidden_photos_need_a_confirmed_password() {
    let w = areas();
    let plain = viewer(&w.cat, w.alice);
    let session = session_viewer(&w.cat, w.alice, b"plain-cookie", false);
    let elevated = session_viewer(&w.cat, w.alice, b"elevated-cookie", true);
    let r = w.cat.reader().unwrap();

    for v in [&plain, &session] {
        assert_eq!(names(&w.cat, v, &AssetFilter::default()), ["g", "n"]);
        assert!(matches!(
            r.timeline(v, &area(Area::Hidden), None, 10),
            Err(Error::HiddenLocked)
        ));
        // Hidden and trashed is still hidden.
        assert_eq!(names(&w.cat, v, &area(Area::Trash)), ["t"]);
        // Not by id, not in search, not in albums, not in counts.
        let all = r.counts(v, &Narrowing::default()).unwrap();
        assert_eq!(
            (all.library, all.hidden, all.trash, all.vault_only),
            (2, None, 1, 1)
        );
        let hits = r
            .search(
                v,
                &SearchQuery {
                    text: Some("lighthouse"),
                    filter: AssetFilter {
                        area: Some(Area::Trash),
                        ..AssetFilter::default()
                    },
                    ..SearchQuery::default()
                },
                None,
                10,
            )
            .unwrap();
        assert_eq!(hits.items.len(), 1);
        let album = &r.albums(v, &Narrowing::default()).unwrap()[0];
        assert_eq!(album.count, 1);
        assert!(r.may_see_hidden(v).is_ok_and(|h| !h));
    }
    let h = asset_id(&w.cat, &elevated, Area::Hidden, "h").unwrap();
    assert!(!sees_asset(&w.cat, &plain, h));
    assert!(!sees_asset(&w.cat, &session, h));
    assert!(sees_asset(&w.cat, &elevated, h));

    // With the password confirmed: the hidden area opens; the timeline
    // and albums still leave hidden photos out, as Photos does.
    assert_eq!(names(&w.cat, &elevated, &area(Area::Hidden)), ["h"]);
    assert_eq!(
        names(&w.cat, &elevated, &AssetFilter::default()),
        ["g", "n"]
    );
    assert_eq!(names(&w.cat, &elevated, &area(Area::Trash)), ["ht", "t"]);
    let album = &r.albums(&elevated, &Narrowing::default()).unwrap()[0];
    assert_eq!(album.count, 1);
    // The cover iCloud chose is hidden, so the first visible member is used.
    assert_ne!(album.cover, Some(h));
    let counts = r.counts(&elevated, &Narrowing::default()).unwrap();
    assert_eq!(counts.hidden, Some(1));
    drop(r);

    // Elevation ends.
    let now = now_ms();
    let session_id = elevated.session().unwrap();
    w.cat
        .writer()
        .unwrap()
        .elevate_session(session_id, now - 1, now)
        .unwrap();
    assert!(!sees_asset(&w.cat, &elevated, h));
}

#[test]
fn photos_that_left_icloud_stay_in_the_library() {
    let w = areas();
    let v = viewer(&w.cat, w.alice);
    assert_eq!(names(&w.cat, &v, &AssetFilter::default()), ["g", "n"]);
    let only_vault = AssetFilter {
        in_icloud: Some(false),
        ..AssetFilter::default()
    };
    assert_eq!(names(&w.cat, &v, &only_vault), ["g"]);
    let g = asset_id(&w.cat, &v, Area::Library, "g").unwrap();
    let r = w.cat.reader().unwrap();
    let d = r.asset(&v, g).unwrap().unwrap();
    assert_eq!(d.summary.icloud_state, IcloudState::Gone);
    assert_eq!(d.summary.area, Area::Library);
    assert!(
        r.asset_file_of_kind(&v, g, FileKind::Original)
            .unwrap()
            .is_some()
    );
    // Counted for "freed for iCloud", only in the accounts the viewer sees.
    let only = r.vault_only(&v).unwrap();
    assert_eq!(only.len(), 1);
    assert_eq!((only[0].account, only[0].items), (w.acc_a, 1));
    assert!(only[0].bytes > 0);
    let bob = viewer(&w.cat, w.bob);
    assert!(r.vault_only(&bob).unwrap().iter().all(|o| o.items == 0));
    // In the review of recent departures, for Alice only.
    let page = r.left_icloud(&v, 30, None, 10, T0 + DAY).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].0.id, g);
    assert!(
        r.left_icloud(&bob, 30, None, 10, T0 + DAY)
            .unwrap()
            .items
            .is_empty()
    );
    // Search finds it like any photo; photos in the trash it does not.
    let hits = r
        .search(
            &v,
            &SearchQuery {
                text: Some("lighthouse"),
                ..SearchQuery::default()
            },
            None,
            10,
        )
        .unwrap();
    let mut found: Vec<String> = hits
        .items
        .iter()
        .map(|s| r.asset(&v, s.id).unwrap().unwrap().record_name)
        .collect();
    found.sort();
    assert_eq!(found, ["g", "n"]);
    drop(r);
    // Back in iCloud: still where it was, no longer "only in the vault".
    let mut back = asset("g", T0 + 5 * HOUR);
    back.change_tag = Some("t2".into());
    back.title = Some("lighthouse g".into());
    apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(back))]);
    assert!(names(&w.cat, &v, &only_vault).is_empty());
}

#[test]
fn a_master_shared_by_a_hidden_and_a_visible_asset() {
    let w = world();
    let mut visible = asset("vis", T0);
    visible.master_record = Some("m-shared".into());
    let mut hidden = asset("hid", T0 + HOUR);
    hidden.master_record = Some("m-shared".into());
    hidden.hidden = true;
    let mut m = master("shared", "SHARED.HEIC");
    m.record_name = "m-shared".into();
    apply(
        &w.cat,
        w.lib_a,
        &[
            RecordChange::Asset(Box::new(visible)),
            RecordChange::Asset(Box::new(hidden)),
            RecordChange::Master(Box::new(m)),
        ],
    );
    download_all(&w.cat, w.acc_a, None);
    let plain = viewer(&w.cat, w.alice);
    let elevated = session_viewer(&w.cat, w.alice, b"cookie", true);
    let vis = asset_id(&w.cat, &plain, Area::Library, "vis").unwrap();
    let hid = asset_id(&w.cat, &elevated, Area::Hidden, "hid").unwrap();
    let r = w.cat.reader().unwrap();
    let original = r
        .asset(&plain, vis)
        .unwrap()
        .unwrap()
        .files
        .into_iter()
        .find(|f| f.kind == FileKind::Original)
        .unwrap()
        .id;
    assert!(r.asset_file(&plain, vis, original).unwrap().is_some());
    assert!(r.asset_file(&plain, hid, original).unwrap().is_none());
    assert!(r.asset_file(&elevated, hid, original).unwrap().is_some());
}

fn token(
    w: &World,
    hash: &[u8],
    scopes: &[TokenScope],
    accounts: &[AccountId],
    namespace: Option<&str>,
    expires_at: Option<i64>,
) -> Result<TokenId> {
    w.cat.writer().unwrap().create_api_token(
        &Actor::user(w.admin),
        &NewApiToken {
            name: "analyser",
            token_hash: hash,
            hint: Some("icv_ab"),
            scopes,
            accounts,
            namespace,
            expires_at,
        },
        T0,
    )
}

#[test]
fn api_tokens_are_bounded_by_their_scopes_and_their_creator() {
    let w = populated();
    let actor = Actor::user(w.admin);
    // Without a grant of their own, an administrator cannot mint a token.
    let err = token(
        &w,
        b"t0",
        &[TokenScope::CatalogRead],
        &[w.acc_a],
        None,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)));
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_a,
            w.admin,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    let read_only = token(
        &w,
        b"t1",
        &[TokenScope::CatalogRead],
        &[w.acc_a],
        None,
        None,
    )
    .unwrap();
    // Nor for an account they have no grant on, even next to one they do.
    assert!(
        token(
            &w,
            b"t2",
            &[TokenScope::CatalogRead],
            &[w.acc_a, w.acc_b],
            None,
            None
        )
        .is_err()
    );

    let r = w.cat.reader().unwrap();
    let tv = r.viewer_for_api_token(b"t1").unwrap().unwrap();
    assert_eq!(tv.token(), Some(read_only));
    assert_eq!(timeline_ids(&w.cat, &tv, &AssetFilter::default()).len(), 2);
    let a1 = asset_id(&w.cat, &tv, Area::Library, "a1").unwrap();
    // catalog:read, not files:read.
    assert!(matches!(
        r.asset_file_of_kind(&tv, a1, FileKind::Original),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        r.derivative(&tv, a1, Purpose::Thumb),
        Err(Error::Forbidden(_))
    ));
    assert!(!sees_asset_by_detail(&w.cat, &tv, b1_id(&w)));
    drop(r);

    // A files-only token cannot read metadata.
    token(&w, b"t3", &[TokenScope::FilesRead], &[w.acc_a], None, None).unwrap();
    let fv = w
        .cat
        .reader()
        .unwrap()
        .viewer_for_api_token(b"t3")
        .unwrap()
        .unwrap();
    assert!(matches!(
        w.cat
            .reader()
            .unwrap()
            .timeline(&fv, &AssetFilter::default(), None, 10),
        Err(Error::Forbidden(_))
    ));
    assert!(
        w.cat
            .reader()
            .unwrap()
            .asset_file_of_kind(&fv, a1, FileKind::Original)
            .unwrap()
            .is_some()
    );

    // The creator loses the grant: the token goes blind with them.
    w.cat
        .writer()
        .unwrap()
        .revoke_access(&actor, w.acc_a, w.admin, T0)
        .unwrap();
    assert!(timeline_ids(&w.cat, &tv, &AssetFilter::default()).is_empty());
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_a,
            w.admin,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    assert_eq!(timeline_ids(&w.cat, &tv, &AssetFilter::default()).len(), 2);

    // Revoked and expired tokens stop working, also as a held viewer.
    w.cat
        .writer()
        .unwrap()
        .revoke_api_token(&actor, read_only, T0)
        .unwrap();
    // Revoking it again finds nothing to revoke.
    assert!(matches!(
        w.cat
            .writer()
            .unwrap()
            .revoke_api_token(&actor, read_only, T0),
        Err(Error::NotFound(_))
    ));
    let r = w.cat.reader().unwrap();
    assert!(r.viewer_for_api_token(b"t1").unwrap().is_none());
    assert!(matches!(
        r.timeline(&tv, &AssetFilter::default(), None, 10),
        Err(Error::Unauthenticated)
    ));
    drop(r);
    token(
        &w,
        b"t4",
        &[TokenScope::CatalogRead],
        &[w.acc_a],
        None,
        Some(now_ms() - 1),
    )
    .unwrap();
    assert!(
        w.cat
            .reader()
            .unwrap()
            .viewer_for_api_token(b"t4")
            .unwrap()
            .is_none()
    );

    // Tokens never see hidden photos.
    let mut hidden = asset("a3", T0 + 5 * DAY);
    hidden.hidden = true;
    apply(
        &w.cat,
        w.lib_a,
        &[
            RecordChange::Asset(Box::new(hidden)),
            RecordChange::Master(Box::new(master("a3", "HIDDEN.HEIC"))),
        ],
    );
    download_all(&w.cat, w.acc_a, None);
    token(
        &w,
        b"t5",
        &[TokenScope::CatalogRead],
        &[w.acc_a],
        None,
        None,
    )
    .unwrap();
    let hv = w
        .cat
        .reader()
        .unwrap()
        .viewer_for_api_token(b"t5")
        .unwrap()
        .unwrap();
    assert!(matches!(
        w.cat
            .reader()
            .unwrap()
            .timeline(&hv, &area(Area::Hidden), None, 10),
        Err(Error::HiddenLocked)
    ));
    let events = w.cat.reader().unwrap().events(&hv, None, 1000).unwrap();
    assert!(
        events
            .iter()
            .all(|e| e.payload["filename"] != "HIDDEN.HEIC")
    );
    let alice_elevated = session_viewer(&w.cat, w.alice, b"cookie", true);
    let events = w
        .cat
        .reader()
        .unwrap()
        .events(&alice_elevated, None, 1000)
        .unwrap();
    assert!(
        events
            .iter()
            .any(|e| e.payload["filename"] == "HIDDEN.HEIC")
    );
}

fn sees_asset_by_detail(cat: &Catalog, v: &Viewer, asset: AssetId) -> bool {
    cat.reader().unwrap().asset(v, asset).unwrap().is_some()
}

#[test]
fn annotations_stay_in_their_namespace() {
    let w = populated();
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_a,
            w.admin,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    // annotations:write needs a namespace.
    assert!(matches!(
        token(
            &w,
            b"x",
            &[TokenScope::AnnotationsWrite],
            &[w.acc_a],
            None,
            None
        ),
        Err(Error::Invalid(_))
    ));
    token(
        &w,
        b"tagger",
        &[TokenScope::CatalogRead, TokenScope::AnnotationsWrite],
        &[w.acc_a],
        Some("org.example.tagger"),
        None,
    )
    .unwrap();
    token(
        &w,
        b"reader",
        &[TokenScope::CatalogRead],
        &[w.acc_a],
        None,
        None,
    )
    .unwrap();
    let r = w.cat.reader().unwrap();
    let tagger = r.viewer_for_api_token(b"tagger").unwrap().unwrap();
    let reader = r.viewer_for_api_token(b"reader").unwrap().unwrap();
    drop(r);
    let alice = viewer(&w.cat, w.alice);
    let a1 = asset_id(&w.cat, &alice, Area::Library, "a1").unwrap();
    let b1 = b1_id(&w);
    let body = json!({"tags": ["sailboat", "pier"], "description": "a boat at the pier"});
    let mut wr = w.cat.writer().unwrap();
    wr.put_annotation(&tagger, a1, "org.example.tagger", &body, T0)
        .unwrap();
    assert!(matches!(
        wr.put_annotation(&tagger, a1, "org.example.other", &body, T0),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        wr.put_annotation(&reader, a1, "org.example.tagger", &body, T0),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        wr.put_annotation(&alice, a1, "org.example.tagger", &body, T0),
        Err(Error::Forbidden(_))
    ));
    // Bob's photo is out of the token's reach: it reads as absent.
    assert!(matches!(
        wr.put_annotation(&tagger, b1, "org.example.tagger", &body, T0),
        Err(Error::NotFound(_))
    ));
    drop(wr);

    let r = w.cat.reader().unwrap();
    let anns = r.annotations(&alice, a1).unwrap().unwrap();
    assert_eq!(anns.len(), 1);
    assert_eq!(anns[0].body["tags"][0], "sailboat");
    // Written text is searchable for those who may see the photo.
    let hits = r
        .search(
            &alice,
            &SearchQuery {
                text: Some("sailboat"),
                ..SearchQuery::default()
            },
            None,
            10,
        )
        .unwrap();
    assert_eq!(hits.items.len(), 1);
    let bob = viewer(&w.cat, w.bob);
    let hits = r
        .search(
            &bob,
            &SearchQuery {
                text: Some("sailboat"),
                ..SearchQuery::default()
            },
            None,
            10,
        )
        .unwrap();
    assert!(hits.items.is_empty());
    let changed: Vec<Event> = r
        .events(&alice, None, 1000)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == ANNOTATION_CHANGED)
        .collect();
    assert_eq!(changed.len(), 1);
    assert!(
        r.events(&bob, None, 1000)
            .unwrap()
            .iter()
            .all(|e| e.kind != ANNOTATION_CHANGED)
    );
}

#[test]
fn webhooks_get_only_what_their_creator_may_see() {
    let w = world();
    let actor = Actor::user(w.admin);
    let integration = |accounts: &[AccountId]| {
        w.cat.writer().unwrap().create_integration(
            &actor,
            &NewIntegration {
                name: "analyser",
                url: "http://192.0.2.10/hook",
                sealed_secret: b"sealed",
                key_id: "k1",
                event_kinds: &[],
                filter: json!({}),
                batch: false,
                accounts,
            },
            T0,
        )
    };
    assert!(matches!(integration(&[w.acc_a]), Err(Error::Forbidden(_))));
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_a,
            w.admin,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    let hook = integration(&[w.acc_a]).unwrap();

    let mut changes = pair("a1", T0, "A1.HEIC");
    let mut hidden = pair("a2", T0, "A2.HEIC");
    if let RecordChange::Asset(a) = &mut hidden[0] {
        a.hidden = true;
    }
    changes.extend(hidden);
    apply(&w.cat, w.lib_a, &changes);
    apply(&w.cat, w.lib_b, &pair("b1", T0, "B1.HEIC"));
    download_all(&w.cat, w.acc_a, None);
    download_all(&w.cat, w.acc_b, None);

    let mut wr = w.cat.writer().unwrap();
    assert_eq!(wr.fan_out_deliveries(1000, T0).unwrap(), 1);
    let tasks = wr.claim_deliveries(10, 60_000, T0).unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].integration, hook);
    assert_eq!(tasks[0].event.payload["filename"], "A1.HEIC");
    wr.finish_delivery(
        tasks[0].delivery,
        &DeliveryResult {
            success: false,
            status: Some(500),
            error: Some("server error"),
            ..DeliveryResult::default()
        },
        &RetryPolicy::default(),
        T0,
    )
    .unwrap();
    // Not due yet; then due.
    assert!(wr.claim_deliveries(10, 60_000, T0 + 1).unwrap().is_empty());
    let again = wr.claim_deliveries(10, 60_000, T0 + DAY).unwrap();
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].attempt, 2);
    wr.finish_delivery(
        again[0].delivery,
        &DeliveryResult {
            success: true,
            status: Some(200),
            ..DeliveryResult::default()
        },
        &RetryPolicy::default(),
        T0 + DAY,
    )
    .unwrap();

    // The creator loses the grant: new events are not delivered.
    wr.revoke_access(&actor, w.acc_a, w.admin, T0).unwrap();
    drop(wr);
    apply(&w.cat, w.lib_a, &pair("a4", T0, "A4.HEIC"));
    download_all(&w.cat, w.acc_a, None);
    assert_eq!(
        w.cat
            .writer()
            .unwrap()
            .fan_out_deliveries(1000, T0)
            .unwrap(),
        0
    );
    let log = w.cat.reader().unwrap().deliveries(hook, None, 10).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].state, "delivered");
    assert_eq!(log[0].attempts, 2);
}

/// Queued deliveries are checked again when they go out; a webhook's reach
/// moves only with someone who has it; tests and resends go to one webhook.
#[test]
fn webhook_changes_tests_and_resends_stay_within_reach() {
    let w = world();
    share_with_root(&w);
    let root = Actor::user(w.root);
    let admin = Actor::user(w.admin);
    let hook = w
        .cat
        .writer()
        .unwrap()
        .create_integration(
            &root,
            &NewIntegration {
                name: "analyser",
                url: "http://192.0.2.10/hook",
                sealed_secret: b"sealed",
                key_id: "k1",
                event_kinds: &[],
                filter: json!({}),
                batch: false,
                accounts: &[w.acc_a],
            },
            T0,
        )
        .unwrap();
    // An administrator without a grant may rename it, not redirect it.
    let mut wr = w.cat.writer().unwrap();
    let rename = IntegrationChange {
        name: Some("renamed"),
        ..IntegrationChange::default()
    };
    wr.update_integration(&admin, hook, &rename, T0).unwrap();
    let redirect = IntegrationChange {
        url: Some("http://198.51.100.7/steal"),
        ..IntegrationChange::default()
    };
    assert!(matches!(
        wr.update_integration(&admin, hook, &redirect, T0),
        Err(Error::Forbidden(_))
    ));
    let widen = IntegrationChange {
        accounts: Some(&[w.acc_a, w.acc_b]),
        ..IntegrationChange::default()
    };
    assert!(matches!(
        wr.update_integration(&admin, hook, &widen, T0),
        Err(Error::Forbidden(_))
    ));
    drop(wr);
    let i = w.cat.reader().unwrap().integration(hook).unwrap().unwrap();
    assert_eq!(
        (i.name.as_str(), i.url.as_str()),
        ("renamed", "http://192.0.2.10/hook")
    );
    assert_eq!(i.accounts, vec![w.acc_a]);
    assert_eq!(i.created_by, Some(w.root));

    // A photo is queued, then the account leaves the webhook's reach
    // before it goes out: withheld, not sent.
    apply(&w.cat, w.lib_a, &pair("a1", T0, "A1.HEIC"));
    download_all(&w.cat, w.acc_a, None);
    let mut wr = w.cat.writer().unwrap();
    assert_eq!(wr.fan_out_deliveries(1000, T0).unwrap(), 1);
    // The super administrator gives the webhook to a user's account they
    // see, and becomes (stays) its creator; account A is no longer in it.
    let only_b = IntegrationChange {
        accounts: Some(&[w.acc_b]),
        ..IntegrationChange::default()
    };
    wr.update_integration(&root, hook, &only_b, T0).unwrap();
    assert!(wr.claim_deliveries(10, 60_000, T0).unwrap().is_empty());
    let log = w.cat.reader().unwrap().deliveries(hook, None, 10).unwrap();
    assert_eq!(
        (log[0].state.as_str(), log[0].last_error.as_deref()),
        ("failed", Some("withheld"))
    );

    // A test goes to this webhook only, also while it is off, and is
    // tried once.
    let other = wr
        .create_integration(
            &root,
            &NewIntegration {
                name: "other",
                url: "http://192.0.2.11/hook",
                sealed_secret: b"sealed",
                key_id: "k1",
                event_kinds: &[],
                filter: json!({}),
                batch: false,
                accounts: &[w.acc_a, w.acc_b],
            },
            T0,
        )
        .unwrap();
    wr.set_integration_enabled(&root, hook, false, T0).unwrap();
    let test = wr.queue_test_delivery(&root, hook, T0).unwrap();
    assert_eq!(wr.fan_out_deliveries(1000, T0).unwrap(), 0);
    let tasks = wr.claim_deliveries(10, 60_000, T0).unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!((tasks[0].delivery, tasks[0].integration), (test, hook));
    assert_eq!(tasks[0].event.kind, WEBHOOK_TEST);
    assert_eq!(tasks[0].event.account, None);
    wr.finish_delivery(
        test,
        &DeliveryResult {
            success: false,
            error: Some("connect"),
            ..DeliveryResult::default()
        },
        &RetryPolicy::default(),
        T0,
    )
    .unwrap();
    drop(wr);
    let r = w.cat.reader().unwrap();
    let d = r.delivery(hook, test).unwrap().unwrap();
    assert_eq!((d.state.as_str(), d.attempts), ("failed", 1));
    assert!(r.delivery(other, test).unwrap().is_none());
    assert!(r.deliveries(other, None, 10).unwrap().is_empty());
    // No pull sees a test.
    let root_viewer = viewer(&w.cat, w.root);
    assert!(
        r.events(&root_viewer, None, 1000)
            .unwrap()
            .iter()
            .all(|e| e.kind != WEBHOOK_TEST)
    );
    assert_eq!(
        r.latest_delivery_states().unwrap(),
        vec![(hook, "failed".to_owned())]
    );
    drop(r);

    // Resend: the same delivery again from 0 tries.
    let mut wr = w.cat.writer().unwrap();
    wr.redeliver(&root, hook, test, T0 + 1).unwrap();
    assert!(matches!(
        wr.redeliver(&root, other, test, T0 + 1),
        Err(Error::NotFound(_))
    ));
    drop(wr);
    let d = w
        .cat
        .reader()
        .unwrap()
        .delivery(hook, test)
        .unwrap()
        .unwrap();
    assert_eq!((d.state.as_str(), d.attempts), ("pending", 0));

    // Turned on again, a webhook starts after the newest event.
    apply(&w.cat, w.lib_b, &pair("b1", T0, "B1.HEIC"));
    download_all(&w.cat, w.acc_b, None);
    let mut wr = w.cat.writer().unwrap();
    wr.set_integration_enabled(&root, hook, true, T0).unwrap();
    // Only `other` gets b1's event.
    assert_eq!(wr.fan_out_deliveries(1000, T0).unwrap(), 1);
    drop(wr);
    assert_eq!(
        w.cat
            .reader()
            .unwrap()
            .deliveries(hook, None, 10)
            .unwrap()
            .len(),
        2
    );
    // Unknown webhooks are not found.
    assert!(matches!(
        w.cat
            .writer()
            .unwrap()
            .delete_integration(&root, IntegrationId::new(9999), T0),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn derivatives_follow_their_asset() {
    let w = populated();
    let alice = viewer(&w.cat, w.alice);
    let bob = viewer(&w.cat, w.bob);
    let a1 = asset_id(&w.cat, &alice, Area::Library, "a1").unwrap();
    let a2 = asset_id(&w.cat, &alice, Area::Library, "a2").unwrap();
    let b1 = b1_id(&w);
    let r = w.cat.reader().unwrap();
    let thumb_of = |v: &Viewer, id: AssetId| {
        r.asset(v, id)
            .unwrap()
            .unwrap()
            .files
            .into_iter()
            .find(|f| f.kind == FileKind::Thumb)
            .unwrap()
            .id
    };
    let a1_thumb = thumb_of(&alice, a1);
    let b1_thumb = thumb_of(&bob, b1);
    drop(r);
    let mut wr = w.cat.writer().unwrap();
    let apple = |file| DerivativeInput {
        purpose: Purpose::Thumb,
        source: DerivativeSource::Apple,
        file: Some(file),
        path: None,
        format: Some("jpeg"),
        width: Some(342),
        height: Some(256),
        size: Some(20_000),
        content_hash: Some("c0ffee"),
        state: DerivativeState::Ready,
        error: None,
    };
    wr.put_derivative(a1, &apple(a1_thumb), T0).unwrap();
    // A derivative wired to another account's file serves nothing.
    wr.put_derivative(a2, &apple(b1_thumb), T0).unwrap();
    wr.put_derivative(
        b1,
        &DerivativeInput {
            source: DerivativeSource::Local,
            file: None,
            path: Some("b1/preview.webp"),
            purpose: Purpose::Preview,
            ..apple(b1_thumb)
        },
        T0,
    )
    .unwrap();
    drop(wr);
    let r = w.cat.reader().unwrap();
    let loc = r.derivative(&alice, a1, Purpose::Thumb).unwrap().unwrap();
    assert_eq!(loc.content_hash.as_deref(), Some("c0ffee"));
    assert_eq!(loc.file.unwrap().root, "");
    assert!(r.derivative(&alice, a2, Purpose::Thumb).unwrap().is_none());
    assert!(
        r.derivative(&alice, b1, Purpose::Preview)
            .unwrap()
            .is_none()
    );
    let preview = r.derivative(&bob, b1, Purpose::Preview).unwrap().unwrap();
    assert_eq!(preview.cache_path.as_deref(), Some("b1/preview.webp"));
    // The grid gets the thumbnail's identity.
    let page = r
        .timeline(&alice, &AssetFilter::default(), None, 10)
        .unwrap();
    let s = page.items.iter().find(|s| s.id == a1).unwrap();
    assert_eq!(
        s.thumb.as_ref().unwrap().content_hash.as_deref(),
        Some("c0ffee")
    );
    // Backup files carry the account's folder as their root.
    let orig = r
        .asset_file_of_kind(&alice, a1, FileKind::Original)
        .unwrap()
        .unwrap();
    assert_eq!(orig.root, "/icloud/alpha");
    assert_eq!(orig.filename.as_deref(), Some("IMG_A1.HEIC"));
}

#[test]
fn events_about_a_photo_hidden_later_are_withheld() {
    let w = world();
    let actor = Actor::user(w.admin);
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_a,
            w.admin,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    let hook = w
        .cat
        .writer()
        .unwrap()
        .create_integration(
            &actor,
            &NewIntegration {
                name: "analyser",
                url: "http://192.0.2.10/hook",
                sealed_secret: b"sealed",
                key_id: "k1",
                event_kinds: &[],
                filter: json!({}),
                batch: false,
                accounts: &[w.acc_a],
            },
            T0,
        )
        .unwrap();
    // Announced while visible, hidden afterwards, before delivery.
    let mut changes = pair("x", T0, "PRIVATE.HEIC");
    changes.extend(pair("y", T0, "PUBLIC.HEIC"));
    apply(&w.cat, w.lib_a, &changes);
    download_all(&w.cat, w.acc_a, None);
    let mut hidden = asset("x", T0);
    hidden.change_tag = Some("t2".into());
    hidden.hidden = true;
    apply(&w.cat, w.lib_a, &[RecordChange::Asset(Box::new(hidden))]);

    token(
        &w,
        b"fresh",
        &[TokenScope::CatalogRead],
        &[w.acc_a],
        None,
        None,
    )
    .unwrap();
    let tv = w
        .cat
        .reader()
        .unwrap()
        .viewer_for_api_token(b"fresh")
        .unwrap()
        .unwrap();
    let plain = viewer(&w.cat, w.alice);
    let elevated = session_viewer(&w.cat, w.alice, b"cookie", true);
    let names = |v: &Viewer| -> Vec<String> {
        w.cat
            .reader()
            .unwrap()
            .events(v, None, 1000)
            .unwrap()
            .into_iter()
            .filter_map(|e| e.payload["filename"].as_str().map(str::to_owned))
            .collect()
    };
    for v in [&tv, &plain] {
        let seen = names(v);
        assert!(seen.contains(&"PUBLIC.HEIC".to_string()));
        assert!(!seen.contains(&"PRIVATE.HEIC".to_string()), "{seen:?}");
    }
    assert!(names(&elevated).contains(&"PRIVATE.HEIC".to_string()));
    let mut wr = w.cat.writer().unwrap();
    assert_eq!(wr.fan_out_deliveries(1000, T0).unwrap(), 1);
    let tasks = wr.claim_deliveries(10, 60_000, T0).unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].integration, hook);
    assert_eq!(tasks[0].event.payload["filename"], "PUBLIC.HEIC");
}

#[test]
fn people_libraries_and_single_annotations_are_scoped() {
    let w = populated();
    for (lib, name) in [(w.lib_a, "person-a"), (w.lib_b, "person-b")] {
        apply(
            &w.cat,
            lib,
            &[RecordChange::Person(Box::new(PersonRecord {
                record_name: name.into(),
                full_name: Some(name.into()),
                ..PersonRecord::default()
            }))],
        );
    }
    let alice = viewer(&w.cat, w.alice);
    let bob = viewer(&w.cat, w.bob);
    let r = w.cat.reader().unwrap();
    let people = r.people(&alice, &Narrowing::default()).unwrap();
    assert_eq!(people.len(), 1);
    assert_eq!(people[0].full_name.as_deref(), Some("person-a"));
    let libs = r.visible_libraries(&alice).unwrap();
    assert_eq!(libs.len(), 1);
    assert_eq!(libs[0].id, w.lib_a);
    assert!(libs[0].sync_token.is_none());
    let admin = viewer(&w.cat, w.admin);
    assert!(r.visible_libraries(&admin).unwrap().is_empty());
    assert!(r.people(&admin, &Narrowing::default()).unwrap().is_empty());
    assert!(r.visible_account_list(&admin).unwrap().is_empty());
    drop(r);

    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.bob),
            w.acc_b,
            w.admin,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    token(
        &w,
        b"tagger",
        &[TokenScope::CatalogRead, TokenScope::AnnotationsWrite],
        &[w.acc_b],
        Some("tags"),
        None,
    )
    .unwrap();
    let tv = w
        .cat
        .reader()
        .unwrap()
        .viewer_for_api_token(b"tagger")
        .unwrap()
        .unwrap();
    let b1 = b1_id(&w);
    w.cat
        .writer()
        .unwrap()
        .put_annotation(&tv, b1, "tags", &json!({"tags": ["kite"]}), T0)
        .unwrap();
    let r = w.cat.reader().unwrap();
    assert!(r.annotation(&bob, b1, "tags").unwrap().is_some());
    assert!(r.annotation(&tv, b1, "tags").unwrap().is_some());
    assert!(r.annotation(&alice, b1, "tags").unwrap().is_none());
    assert!(r.annotations(&alice, b1).unwrap().is_none());
}

/// Every photo read, by count, for one viewer over `populated()`.
fn reach(cat: &Catalog, v: &Viewer, b1: AssetId) -> (usize, bool, usize, usize, usize, usize) {
    let r = cat.reader().unwrap();
    let timeline = timeline_ids(cat, v, &AssetFilter::default()).len();
    let albums = r.albums(v, &Narrowing::default()).unwrap().len();
    let events = r
        .events(v, None, 1000)
        .unwrap()
        .iter()
        .filter(|e| e.kind == ASSET_ADDED)
        .count();
    let libraries = r.visible_libraries(v).unwrap().len();
    let accounts = r.visible_account_list(v).unwrap().len();
    (
        timeline,
        sees_asset(cat, v, b1),
        albums,
        events,
        libraries,
        accounts,
    )
}

#[test]
fn the_super_administrator_sees_only_what_is_shared_with_them() {
    let w = populated();
    for (lib, name) in [(w.lib_a, "pa"), (w.lib_b, "pb")] {
        apply(
            &w.cat,
            lib,
            &[RecordChange::Person(Box::new(PersonRecord {
                record_name: name.into(),
                ..PersonRecord::default()
            }))],
        );
    }
    let root = viewer(&w.cat, w.root);
    let admin = viewer(&w.cat, w.admin);
    let b1 = b1_id(&w);
    // Like any administrator without a grant: nothing.
    assert_eq!(reach(&w.cat, &root, b1), (0, false, 0, 0, 0, 0));
    assert_eq!(reach(&w.cat, &admin, b1), (0, false, 0, 0, 0, 0));
    {
        let r = w.cat.reader().unwrap();
        assert!(r.visible_drive_accounts(&root).unwrap().is_empty());
        assert!(r.people(&root, &Narrowing::default()).unwrap().is_empty());
        assert_eq!(r.counts(&root, &Narrowing::default()).unwrap().library, 0);
        assert!(r.asset_records(&root, b1).unwrap().is_none());
        assert!(
            r.asset_file_of_kind(&root, b1, FileKind::Original)
                .unwrap()
                .is_none()
        );
    }
    // Nobody gives themself access, administrators included, nor the
    // super administrator signed in as someone, to either of the two.
    let mut wr = w.cat.writer().unwrap();
    for (actor, user) in [
        (Actor::user(w.root), w.root),
        (Actor::user(w.admin), w.admin),
        (Actor::user(w.admin).signed_in_by(w.root), w.root),
        (Actor::user(w.admin).signed_in_by(w.root), w.admin),
    ] {
        for role in [AccessRole::Viewer, AccessRole::Owner] {
            assert!(matches!(
                wr.grant_access(&actor, w.acc_b, user, role, T0),
                Err(Error::Forbidden(_))
            ));
        }
    }
    drop(wr);
    assert_eq!(reach(&w.cat, &root, b1), (0, false, 0, 0, 0, 0));
    // Shared by its owner: as any viewer.
    w.cat
        .writer()
        .unwrap()
        .grant_access(&Actor::user(w.bob), w.acc_b, w.root, AccessRole::Viewer, T0)
        .unwrap();
    assert_eq!(reach(&w.cat, &root, b1), (1, true, 1, 1, 1, 1));
    let r = w.cat.reader().unwrap();
    let accounts = r.visible_account_list(&root).unwrap();
    assert_eq!(accounts[0].role, Some(AccessRole::Viewer));
    // The files only with files.
    assert!(r.visible_drive_accounts(&root).unwrap().is_empty());
    // An account added later is not covered.
    drop(r);
    let carol = user(&w.cat, "carol", Role::User);
    let acc_c = account(&w.cat, &Actor::user(w.admin), carol, "charlie");
    let lib_c = library(&w.cat, acc_c, "PrimarySync", LibraryKind::Primary);
    apply(&w.cat, lib_c, &pair("c1", T0, "C1.HEIC"));
    assert_eq!(
        timeline_ids(&w.cat, &root, &AssetFilter::default()).len(),
        1
    );
}

#[test]
fn nobody_lets_themself_see_the_files() {
    let w = world();
    let mut wr = w.cat.writer().unwrap();
    wr.grant_access(
        &Actor::user(w.bob),
        w.acc_b,
        w.admin,
        AccessRole::Viewer,
        T0,
    )
    .unwrap();
    assert!(matches!(
        wr.set_viewer_files(&Actor::user(w.admin), w.acc_b, w.admin, true, T0),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        wr.set_viewer_files(
            &Actor::user(w.bob).signed_in_by(w.root),
            w.acc_b,
            w.root,
            true,
            T0
        ),
        Err(Error::Forbidden(_))
    ));
    // The owner may; taking them away from themself is fine.
    assert!(
        wr.set_viewer_files(&Actor::user(w.bob), w.acc_b, w.admin, true, T0)
            .unwrap()
    );
    assert!(
        wr.set_viewer_files(&Actor::user(w.admin), w.acc_b, w.admin, false, T0)
            .unwrap()
    );
}

#[test]
fn the_super_administrator_needs_a_confirmed_password_for_hidden_photos() {
    let w = areas();
    share_with_root(&w);
    // A hidden photo in Bob's account as well.
    let mut hidden = pair("bh", T0, "BH.HEIC");
    if let RecordChange::Asset(a) = &mut hidden[0] {
        a.hidden = true;
    }
    apply(&w.cat, w.lib_b, &hidden);
    let plain = session_viewer(&w.cat, w.root, b"root-plain", false);
    let elevated = session_viewer(&w.cat, w.root, b"root-elevated", true);
    let r = w.cat.reader().unwrap();
    assert!(matches!(
        r.timeline(&plain, &area(Area::Hidden), None, 10),
        Err(Error::HiddenLocked)
    ));
    assert_eq!(names(&w.cat, &plain, &area(Area::Trash)), ["t"]);
    assert_eq!(names(&w.cat, &elevated, &area(Area::Hidden)), ["bh", "h"]);
    assert_eq!(names(&w.cat, &elevated, &area(Area::Trash)), ["ht", "t"]);
    let h = asset_id(&w.cat, &elevated, Area::Hidden, "h").unwrap();
    assert!(!sees_asset(&w.cat, &plain, h));
    assert!(sees_asset(&w.cat, &elevated, h));
}

#[test]
fn a_signed_out_super_administrator_sees_nothing() {
    let w = populated();
    share_with_root(&w);
    let session = session_viewer(&w.cat, w.root, b"root-cookie", true);
    assert_eq!(
        timeline_ids(&w.cat, &session, &AssetFilter::default()).len(),
        3
    );
    w.cat
        .writer()
        .unwrap()
        .delete_session(session.session().unwrap())
        .unwrap();
    let r = w.cat.reader().unwrap();
    assert!(matches!(
        r.timeline(&session, &AssetFilter::default(), None, 10),
        Err(Error::Unauthenticated)
    ));
    assert!(r.viewer_for_session(b"root-cookie").unwrap().is_none());
}

#[test]
fn the_super_administrator_role_moves_only_by_a_transfer() {
    let w = populated();
    let root_actor = Actor::user(w.root);
    let admin_actor = Actor::user(w.admin);
    let mut wr = w.cat.writer().unwrap();
    let new_user = |role| NewUser {
        username: "second",
        display_name: "second",
        password_hash: None,
        role,
        locale: None,
        must_change_password: false,
    };
    // Never a second one.
    assert!(matches!(
        wr.create_user(&Actor::system(), &new_user(Role::SuperAdmin), T0),
        Err(Error::Conflict(_))
    ));
    assert!(matches!(
        wr.create_user(&root_actor, &new_user(Role::SuperAdmin), T0),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        wr.set_role(&root_actor, w.admin, Role::SuperAdmin, T0),
        Err(Error::Invalid(_))
    ));
    // Never none: not demoted, disabled or deleted, also not by itself.
    for actor in [&root_actor, &admin_actor, &Actor::system()] {
        assert!(matches!(
            wr.set_role(actor, w.root, Role::Admin, T0),
            Err(Error::Conflict(_))
        ));
        assert!(matches!(
            wr.set_user_disabled(actor, w.root, true, T0),
            Err(Error::Conflict(_))
        ));
        assert!(matches!(
            wr.delete_user(actor, w.root, T0),
            Err(Error::Conflict(_))
        ));
    }
    // Other administrators cannot take the account over.
    assert!(matches!(
        wr.set_password_hash(&admin_actor, w.root, "$argon2id$x", false, T0),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        wr.remove_totp(&admin_actor, w.root, T0),
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        wr.transfer_super_admin(&admin_actor, w.admin, T0),
        Err(Error::Forbidden(_))
    ));
    // Not to a disabled user, not to the holder.
    wr.set_user_disabled(&admin_actor, w.bob, true, T0).unwrap();
    assert!(matches!(
        wr.transfer_super_admin(&root_actor, w.bob, T0),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        wr.transfer_super_admin(&root_actor, w.root, T0),
        Err(Error::Invalid(_))
    ));
    drop(wr);

    // The transfer: the role brings no photos with it, and takes none
    // away (Alice shared her account with root).
    w.cat
        .writer()
        .unwrap()
        .grant_access(
            &Actor::user(w.alice),
            w.acc_a,
            w.root,
            AccessRole::Viewer,
            T0,
        )
        .unwrap();
    let root = viewer(&w.cat, w.root);
    let admin = viewer(&w.cat, w.admin);
    assert_eq!(
        timeline_ids(&w.cat, &root, &AssetFilter::default()).len(),
        2
    );
    assert!(timeline_ids(&w.cat, &admin, &AssetFilter::default()).is_empty());
    w.cat
        .writer()
        .unwrap()
        .transfer_super_admin(&root_actor, w.admin, T0)
        .unwrap();
    assert_eq!(
        timeline_ids(&w.cat, &root, &AssetFilter::default()).len(),
        2
    );
    assert!(timeline_ids(&w.cat, &admin, &AssetFilter::default()).is_empty());
    let r = w.cat.reader().unwrap();
    assert_eq!(r.super_admin().unwrap().unwrap().id, w.admin);
    assert_eq!(r.user(w.root).unwrap().unwrap().role, Role::Admin);
    let log = r
        .audit_log(&AuditFilter {
            actions: &[AuditAction::Exact("user.super_admin_transfer".into())],
            ..AuditFilter::default()
        })
        .unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].actor_user, Some(w.root));
    assert_eq!(
        log[0].detail,
        json!({"from": w.root, "to": w.admin, "targetName": "admin"}),
        "the target's name is written with the entry"
    );
    let admins = r
        .users()
        .unwrap()
        .into_iter()
        .filter(|u| u.role == Role::SuperAdmin)
        .count();
    assert_eq!(admins, 1);
    drop(r);
    // The former holder is an ordinary administrator now.
    let mut wr = w.cat.writer().unwrap();
    assert!(matches!(
        wr.transfer_super_admin(&root_actor, w.root, T0),
        Err(Error::Forbidden(_))
    ));
    wr.set_user_disabled(&Actor::user(w.admin), w.root, true, T0)
        .unwrap();
    // The host can still move the role (for a lost account).
    wr.set_user_disabled(&Actor::user(w.admin), w.root, false, T0)
        .unwrap();
    wr.transfer_super_admin(&Actor::system(), w.root, T0)
        .unwrap();
}

#[test]
fn tokens_and_webhooks_of_the_super_administrator() {
    let w = world();
    let root_actor = Actor::user(w.root);
    let make_token = |hash: &'static [u8]| {
        w.cat.writer().unwrap().create_api_token(
            &root_actor,
            &NewApiToken {
                name: "all",
                token_hash: hash,
                hint: None,
                scopes: &[TokenScope::CatalogRead],
                accounts: &[w.acc_a, w.acc_b],
                namespace: None,
                expires_at: None,
            },
            T0,
        )
    };
    let make_hook = || {
        w.cat.writer().unwrap().create_integration(
            &root_actor,
            &NewIntegration {
                name: "all",
                url: "http://192.0.2.10/hook",
                sealed_secret: b"sealed",
                key_id: "k1",
                event_kinds: &[],
                filter: json!({}),
                batch: false,
                accounts: &[w.acc_a, w.acc_b],
            },
            T0,
        )
    };
    // Like any administrator: only accounts shared with them.
    assert!(matches!(make_token(b"early"), Err(Error::Forbidden(_))));
    assert!(matches!(make_hook(), Err(Error::Forbidden(_))));
    share_with_root(&w);
    make_token(b"root-token").unwrap();
    make_hook().unwrap();
    apply(&w.cat, w.lib_a, &pair("a1", T0, "A1.HEIC"));
    apply(&w.cat, w.lib_b, &pair("b1", T0, "B1.HEIC"));
    download_all(&w.cat, w.acc_a, None);
    download_all(&w.cat, w.acc_b, None);
    let tv = w
        .cat
        .reader()
        .unwrap()
        .viewer_for_api_token(b"root-token")
        .unwrap()
        .unwrap();
    assert_eq!(timeline_ids(&w.cat, &tv, &AssetFilter::default()).len(), 2);
    assert_eq!(
        w.cat
            .writer()
            .unwrap()
            .fan_out_deliveries(1000, T0)
            .unwrap(),
        2
    );

    // Alice stops sharing: the token and the webhook keep Bob's account
    // only, whatever the role.
    w.cat
        .writer()
        .unwrap()
        .revoke_access(&Actor::user(w.alice), w.acc_a, w.root, T0)
        .unwrap();
    let seen = timeline_ids(&w.cat, &tv, &AssetFilter::default());
    assert_eq!(seen.len(), 1);
    let r = w.cat.reader().unwrap();
    assert!(
        seen.iter()
            .all(|id| r.asset(&tv, *id).unwrap().unwrap().summary.account == w.acc_b)
    );
    drop(r);
    apply(&w.cat, w.lib_a, &pair("a2", T0, "A2.HEIC"));
    apply(&w.cat, w.lib_b, &pair("b2", T0, "B2.HEIC"));
    download_all(&w.cat, w.acc_a, None);
    download_all(&w.cat, w.acc_b, None);
    assert_eq!(
        w.cat
            .writer()
            .unwrap()
            .fan_out_deliveries(1000, T0)
            .unwrap(),
        1
    );
}
