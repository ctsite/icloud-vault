//! Shared albums in the catalog: kept apart from the library, one card for
//! the same album in two accounts, never shown to third parties, marked
//! when no longer shared, and what following iCloud's deletions waits for.

mod common;

use common::*;
use icv_catalog::*;

const ZONE: &str = "SharedCollection-0000AAAA-1111-2222-3333-444455556666";
const GUID: &str = "B0B0B0B0-0000-4000-8000-000000000001";

fn facts<'a>(
    kind: LibraryKind,
    database: CkDatabase,
    key: &'a str,
    name: &'a str,
    owned: bool,
    members: &'a [SharedMember],
    folders: &'a [(String, String)],
) -> SharedAlbumFacts<'a> {
    SharedAlbumFacts {
        kind,
        database,
        key,
        zone_owner: Some("_owner"),
        name: Some(name),
        owned,
        owner_id: Some("_owner"),
        owner_name: Some("Kim"),
        members: Some(members),
        allow_contributions: Some(true),
        public: Some(false),
        icloud_created_at: Some(T0),
        raw: None,
        folders,
    }
}

fn members() -> Vec<SharedMember> {
    vec![
        SharedMember {
            id: "_owner".into(),
            name: Some("Kim Lee".into()),
            owner: true,
            accepted: true,
            me: false,
        },
        SharedMember {
            id: "_me".into(),
            name: None,
            owner: false,
            accepted: true,
            me: true,
        },
    ]
}

/// An item of a shared album: its asset (with who added it) and master,
/// whose original goes to the shared-albums folder.
fn item(name: &str, added: i64, by: &str, batch: &str) -> Vec<RecordChange> {
    let mut a = asset(name, added);
    a.taken_at = None;
    a.tz_offset = None;
    a.added_at = Some(added);
    a.shared = Some(SharedItemFacts {
        contributor: Some(by.into()),
        batch: Some(batch.into()),
        batch_at: Some(added),
        position: None,
        likes: None,
    });
    let mut m = master(name, &format!("{name}.JPG"));
    m.files[0].destination = Destination::SharedAlbums;
    vec![
        RecordChange::Asset(Box::new(a)),
        RecordChange::Master(Box::new(m)),
    ]
}

fn album(w: &World, account: AccountId, kind: LibraryKind, owned: bool) -> LibraryId {
    let m = members();
    let folders = vec![("Trip".to_owned(), "trip".to_owned())];
    let db = match (kind, owned) {
        (LibraryKind::SharedCollection, true) => CkDatabase::Private,
        _ => CkDatabase::Shared,
    };
    let key = if kind == LibraryKind::SharedCollection {
        ZONE
    } else {
        GUID
    };
    w.cat
        .writer()
        .unwrap()
        .upsert_shared_album(
            account,
            &facts(kind, db, key, "Trip", owned, &m, &folders),
            T0,
        )
        .unwrap()
}

fn shared_list(cat: &Catalog, v: &Viewer, q: &ListQuery<'_>) -> Vec<AssetId> {
    cat.reader()
        .unwrap()
        .list_page(v, q, PageAt::Start, 500)
        .unwrap()
        .items
        .iter()
        .map(|i| i.summary.id)
        .collect()
}

/// Alice's account A has a photo in its library and a shared album with
/// two items.
fn populated() -> (World, LibraryId) {
    let w = world();
    apply(&w.cat, w.lib_a, &pair("lib1", T0, "IMG_1.HEIC"));
    let lib = album(&w, w.acc_a, LibraryKind::SharedCollection, false);
    let mut changes = item("s1", T0 + DAY, "_owner", "b1");
    changes.extend(item("s2", T0 + 2 * DAY, "_me", "b2"));
    apply(&w.cat, lib, &changes);
    download_all(&w.cat, w.acc_a, None);
    (w, lib)
}

#[test]
fn shared_albums_stay_out_of_the_library_and_the_events() {
    let (w, lib) = populated();
    let alice = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    // The timeline holds the library's photo only.
    let timeline = timeline_ids(&w.cat, &alice, &AssetFilter::default());
    assert_eq!(timeline.len(), 1);
    let list = shared_list(&w.cat, &alice, &ListQuery::default());
    assert_eq!(list, timeline);
    // The shared albums' list and the album's own list hold the two items.
    let shared = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_albums: true,
            ..ListQuery::default()
        },
    );
    assert_eq!(shared.len(), 2);
    let one = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_album: Some(lib),
            order: ListOrder::Added,
            ..ListQuery::default()
        },
    );
    assert_eq!(one.len(), 2);
    assert!(!timeline.contains(&one[0]));
    // The item opens, with what the album says about it.
    assert!(r.asset(&alice, one[0]).unwrap().is_some());
    let info = r.shared_item_info(&alice, one[0]).unwrap().unwrap();
    assert_eq!(info.album_name.as_deref(), Some("Trip"));
    assert!(
        info.by_account,
        "the newest was added by the account itself"
    );
    assert_eq!(info.index, Some(1));
    assert_eq!(info.total, 2);
    let older = r.shared_item_info(&alice, one[1]).unwrap().unwrap();
    assert_eq!(older.contributor_name.as_deref(), Some("Kim Lee"));
    assert!(r.shared_item_info(&alice, timeline[0]).unwrap().is_none());
    // The account's figures and its events leave them out.
    assert_eq!(r.account_figures(w.acc_a).unwrap().items, 1);
    let events = r.events(&alice, None, 100).unwrap();
    assert!(!events.is_empty());
    assert!(
        events
            .iter()
            .all(|e| e.asset.is_none_or(|a| timeline.contains(&a))),
        "no event names an item of a shared album"
    );
    // They have figures of their own.
    let f = r.shared_albums_figures(w.acc_a).unwrap();
    assert_eq!((f.albums, f.subscribed, f.items), (1, 1, 2));
    // The search finds them by the album's name and by who added them.
    let found = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_albums: true,
            text: Some("trip"),
            ..ListQuery::default()
        },
    );
    assert_eq!(found.len(), 2);
    let by = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_albums: true,
            text: Some("kim"),
            ..ListQuery::default()
        },
    );
    assert_eq!(by, vec![one[1]]);
    // The album's page: two batches, newest first.
    let d = r.shared_album_detail(&alice, lib).unwrap().unwrap();
    assert_eq!(d.batches.len(), 2);
    assert!(d.batches[0].by_account);
    assert_eq!(d.batches[1].contributor_name.as_deref(), Some("Kim Lee"));
    assert_eq!(d.folder.as_deref(), Some("shared-albums/Trip"));
    let from_batch = r
        .list_page(
            &alice,
            &ListQuery {
                shared_album: Some(lib),
                order: ListOrder::Added,
                ..ListQuery::default()
            },
            PageAt::After(d.batches[1].start),
            10,
        )
        .unwrap();
    assert_eq!(from_batch.items[0].summary.id, one[1]);
}

#[test]
fn others_and_api_tokens_see_no_shared_album() {
    let (w, lib) = populated();
    let bob = viewer(&w.cat, w.bob);
    let r = w.cat.reader().unwrap();
    let alice = viewer(&w.cat, w.alice);
    let item = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_album: Some(lib),
            ..ListQuery::default()
        },
    )[0];
    // Bob sees neither the album nor its items.
    assert!(r.shared_album_cards(&bob, None).unwrap().is_empty());
    assert!(r.shared_album_detail(&bob, lib).unwrap().is_none());
    assert!(r.asset(&bob, item).unwrap().is_none());
    assert!(matches!(
        r.list_page(
            &bob,
            &ListQuery {
                shared_album: Some(lib),
                ..ListQuery::default()
            },
            PageAt::Start,
            10
        ),
        Err(Error::NotFound(_))
    ));
    // A token of Alice's account (made by someone who sees it) sees her
    // library, not her shared album.
    share_with_root(&w);
    let id = w
        .cat
        .writer()
        .unwrap()
        .create_api_token(
            &Actor::user(w.root),
            &NewApiToken {
                name: "analyser",
                token_hash: b"shared-albums-token",
                hint: None,
                scopes: &[TokenScope::CatalogRead, TokenScope::FilesRead],
                accounts: &[w.acc_a],
                namespace: None,
                expires_at: None,
            },
            T0,
        )
        .unwrap();
    let _ = id;
    let token = r
        .viewer_for_api_token(b"shared-albums-token")
        .unwrap()
        .unwrap();
    assert_eq!(
        timeline_ids(&w.cat, &token, &AssetFilter::default()).len(),
        1
    );
    assert!(r.shared_album_cards(&token, None).unwrap().is_empty());
    assert!(r.shared_album_detail(&token, lib).unwrap().is_none());
    assert!(r.asset(&token, item).unwrap().is_none());
    assert!(
        r.asset_file_of_kind(&token, item, FileKind::Original)
            .unwrap()
            .is_none()
    );
    assert!(
        shared_list(
            &w.cat,
            &token,
            &ListQuery {
                shared_albums: true,
                ..ListQuery::default()
            }
        )
        .is_empty()
    );
}

/// Alice links two accounts with the same album: one card for her, one
/// copy each for a viewer of only one of them.
#[test]
fn the_same_album_in_two_accounts_is_one_card() {
    let (w, lib_a) = populated();
    let acc_c = account(&w.cat, &Actor::user(w.admin), w.alice, "charlie");
    // Account C subscribes to the same album, with the same items.
    let lib_c = album(&w, acc_c, LibraryKind::SharedCollection, false);
    let mut changes = item("s1", T0 + DAY, "_owner", "b1");
    changes.extend(item("s2", T0 + 2 * DAY, "_me", "b2"));
    apply(&w.cat, lib_c, &changes);
    let alice = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    let cards = r.shared_album_cards(&alice, None).unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].copies.len(), 2);
    // Neither owns it: the account linked first opens.
    assert_eq!(cards[0].library, lib_a);
    // The search shows each item once.
    let all = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_albums: true,
            ..ListQuery::default()
        },
    );
    assert_eq!(all.len(), 2);
    // The item knows the other account has it too.
    let info = r.shared_item_info(&alice, all[0]).unwrap().unwrap();
    assert_eq!(info.other_accounts, vec![acc_c]);
    // Narrowed to account C, its own copy.
    let only_c = r.shared_album_cards(&alice, Some(&[acc_c])).unwrap();
    assert_eq!(only_c.len(), 1);
    assert_eq!(only_c[0].library, lib_c);
    assert_eq!(only_c[0].copies.len(), 1);
    // Account C owns it after all (say it became the owner's copy): its
    // copy opens.
    let m = members();
    let folders = vec![("Trip".to_owned(), "trip".to_owned())];
    w.cat
        .writer()
        .unwrap()
        .upsert_shared_album(
            acc_c,
            &facts(
                LibraryKind::SharedCollection,
                CkDatabase::Shared,
                ZONE,
                "Trip",
                true,
                &m,
                &folders,
            ),
            T0,
        )
        .unwrap();
    assert_eq!(
        r.shared_album_cards(&alice, None).unwrap()[0].library,
        lib_c
    );
    // One copy no longer shared: the other opens, and the card has no
    // marker; with both unshared, it has one.
    w.cat
        .writer()
        .unwrap()
        .unshare_shared_album(lib_c, None, T0 + 3 * DAY)
        .unwrap();
    let cards = r.shared_album_cards(&alice, None).unwrap();
    assert_eq!(cards[0].library, lib_a);
    assert_eq!(cards[0].unshared_since, None);
    w.cat
        .writer()
        .unwrap()
        .unshare_shared_album(lib_a, None, T0 + 4 * DAY)
        .unwrap();
    let cards = r.shared_album_cards(&alice, None).unwrap();
    assert_eq!(cards[0].unshared_since, Some(T0 + 4 * DAY));
    // Bob, a viewer of account C only, sees its copy alone.
    w.cat
        .writer()
        .unwrap()
        .grant_access(&Actor::user(w.alice), acc_c, w.bob, AccessRole::Viewer, T0)
        .unwrap();
    let bob = viewer(&w.cat, w.bob);
    let cards = r.shared_album_cards(&bob, None).unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].copies, vec![(lib_c, acc_c)]);
}

#[test]
fn an_unshared_album_keeps_its_items_and_a_share_again_clears_the_marker() {
    let (w, lib) = populated();
    let alice = viewer(&w.cat, w.alice);
    let r = w.cat.reader().unwrap();
    assert!(
        w.cat
            .writer()
            .unwrap()
            .unshare_shared_album(lib, None, T0 + 5 * DAY)
            .unwrap()
    );
    // Marked once.
    assert!(
        !w.cat
            .writer()
            .unwrap()
            .unshare_shared_album(lib, None, T0 + 6 * DAY)
            .unwrap()
    );
    let card = &r.shared_album_cards(&alice, None).unwrap()[0];
    assert_eq!(card.unshared_since, Some(T0 + 5 * DAY));
    assert_eq!(card.items, 2, "the items stay");
    // Their items are no longer in iCloud for the account, but not in the
    // review of what left iCloud (that is the library's).
    let first = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_album: Some(lib),
            ..ListQuery::default()
        },
    )[0];
    assert_ne!(
        r.asset(&alice, first).unwrap().unwrap().icloud_state,
        IcloudState::Present
    );
    assert!(
        r.left_icloud(&alice, 30, None, 100, T0 + 7 * DAY)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(r.mirror_summary(w.acc_a, T0 + 7 * DAY).unwrap().due, 0);
    // Shared again.
    album(&w, w.acc_a, LibraryKind::SharedCollection, false);
    assert_eq!(
        r.shared_album_cards(&alice, None).unwrap()[0].unshared_since,
        None
    );
    assert_eq!(r.shared_album_rows(w.acc_a).unwrap()[0].token, None);
}

#[test]
fn following_deletions_waits_for_a_person_and_keeping_sticks() {
    let (w, lib) = populated();
    let since = T0 + DAY;
    w.cat
        .writer()
        .unwrap()
        .unshare_shared_album(lib, None, T0 + 3 * DAY)
        .unwrap();
    let r = w.cat.reader().unwrap();
    let plan = r.shared_follow_plan(w.acc_a, since).unwrap();
    assert_eq!(plan.len(), 1);
    assert!(plan[0].whole);
    assert_eq!(plan[0].due, 2);
    // Turned on after the album left: nothing to follow.
    assert!(
        r.shared_follow_plan(w.acc_a, T0 + 4 * DAY)
            .unwrap()
            .is_empty()
    );
    let mut wr = w.cat.writer().unwrap();
    assert!(wr.hold_shared_album(lib, 2, true, T0 + 3 * DAY).unwrap());
    assert!(!wr.hold_shared_album(lib, 2, true, T0 + 3 * DAY).unwrap());
    // Bob may not decide.
    assert!(matches!(
        wr.resolve_shared_hold(&Actor::user(w.bob), lib, true, T0 + 4 * DAY),
        Err(Error::Forbidden(_))
    ));
    let figures = r.shared_albums_figures(w.acc_a).unwrap();
    assert_eq!(figures.held.len(), 1);
    assert_eq!(
        wr.resolve_shared_hold(&Actor::user(w.alice), lib, true, T0 + 4 * DAY)
            .unwrap()
            .kept,
        2
    );
    drop(wr);
    // Kept: nothing left to follow.
    assert!(r.shared_follow_plan(w.acc_a, since).unwrap().is_empty());
    assert!(r.shared_albums_figures(w.acc_a).unwrap().held.is_empty());
}

#[test]
fn folder_names_are_chosen_once_and_unique() {
    let w = world();
    let m = members();
    let take = |key: &str, name: &str, folders: &[(String, String)]| {
        w.cat
            .writer()
            .unwrap()
            .upsert_shared_album(
                w.acc_a,
                &facts(
                    LibraryKind::SharedStream,
                    CkDatabase::Shared,
                    key,
                    name,
                    false,
                    &m,
                    folders,
                ),
                T0,
            )
            .unwrap()
    };
    let f = |n: &str| (n.to_owned(), n.to_lowercase());
    let a = take("g-1", "Trip", &[f("Trip"), f("Trip (Kim)")]);
    // Another album of the same name (case aside) gets the next choice.
    let b = take("g-2", "TRIP", &[f("TRIP"), f("TRIP (Kim)")]);
    // A rename does not move the folder.
    take("g-1", "Holiday", &[f("Holiday")]);
    let rows = w.cat.reader().unwrap().shared_album_rows(w.acc_a).unwrap();
    let folder = |l: LibraryId| rows.iter().find(|r| r.library == l).unwrap().folder.clone();
    assert_eq!(folder(a).as_deref(), Some("Trip"));
    assert_eq!(folder(b).as_deref(), Some("TRIP (Kim)"));
}

#[test]
fn removed_shared_items_are_in_the_trash_and_come_back() {
    let (w, lib) = populated();
    let alice = viewer(&w.cat, w.alice);
    let items = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_album: Some(lib),
            ..ListQuery::default()
        },
    );
    let n = w
        .cat
        .writer()
        .unwrap()
        .trash_assets(
            &Actor::user(w.alice),
            w.acc_a,
            &items[..1],
            TrashReason::Removed,
            T0 + DAY,
        )
        .unwrap();
    assert_eq!(n, 1);
    let trash = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            area: Area::Trash,
            order: ListOrder::Removed,
            ..ListQuery::default()
        },
    );
    assert_eq!(trash, vec![items[0]]);
    // Not in the album any more, nor in the library's lists.
    let left = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_album: Some(lib),
            ..ListQuery::default()
        },
    );
    assert_eq!(left, vec![items[1]]);
    let r = w.cat.reader().unwrap();
    assert_eq!(r.account_figures(w.acc_a).unwrap().trash, 1);
    // No event tells of it.
    assert!(
        r.events(&alice, None, 100)
            .unwrap()
            .iter()
            .all(|e| e.asset != Some(items[0]))
    );
    w.cat
        .writer()
        .unwrap()
        .restore_assets(&Actor::user(w.alice), w.acc_a, &items[..1], T0 + 2 * DAY)
        .unwrap();
    let back = shared_list(
        &w.cat,
        &alice,
        &ListQuery {
            shared_album: Some(lib),
            ..ListQuery::default()
        },
    );
    assert_eq!(back.len(), 2);
}
