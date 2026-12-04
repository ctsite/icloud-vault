//! The super administrator signing in as another user: who may, what the
//! session says, what is written to the audit log, how it ends (by hand
//! and by itself), the hidden area's password, and that the person sees no
//! trace of it. Which routes answer what meanwhile is in the permission
//! matrix.

mod common;

use std::time::Duration;

use common::*;
use icv_catalog::{AccountId, AccountStatus, Actor, NewApiToken, TokenScope, UserId};
use icv_testkit::library;
use icv_testkit::{AppleAccount, Fake};
use reqwest::Method;
use serde_json::{Value, json};

struct World {
    t: TestServer,
    /// The super administrator, in a browser of its own.
    root: Client,
    root_id: i64,
    ada: Client,
    ada_id: i64,
    ann: Client,
    ann_id: i64,
    /// Ann's account.
    a: i64,
}

async fn world_with(f: impl FnOnce(&mut icv_server::ServerOptions)) -> World {
    let t = TestServer::start_with(f).await;
    let root = t.setup().await;
    let root_id: i64 = my_id(&root).await.parse().unwrap();
    let (ada, ada_id) = t.user(&root, "ada", "admin").await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let a = t.account(ann_id, "ann-photos");
    World {
        t,
        root,
        root_id,
        ada,
        ada_id,
        ann,
        ann_id,
        a,
    }
}

async fn world() -> World {
    world_with(|_| {}).await
}

/// Another browser of the super administrator, signed in as `id`.
async fn as_user(w: &World, id: i64) -> Client {
    let c = w.t.client();
    c.sign_in("root", ROOT_PASSWORD).await;
    let r = c
        .post_empty(&format!("/api/v1/users/{id}/impersonate"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    c
}

async fn audit(c: &Client, query: &str) -> Vec<Value> {
    let r = c.get(&format!("/api/v1/audit?{query}")).await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.body["items"].as_array().unwrap().clone()
}

/// The reasons of the ends written so far, oldest first.
async fn ends(c: &Client) -> Vec<String> {
    let mut v: Vec<String> = audit(c, "action=auth.impersonation_end")
        .await
        .iter()
        .map(|e| e["detail"]["reason"].as_str().unwrap().to_owned())
        .collect();
    v.reverse();
    v
}

/// Opens the hidden area with the super administrator's password.
async fn elevate(c: &Client) {
    let r = c
        .post(
            "/api/v1/session/elevate",
            json!({"password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["elevatedUntil"].is_string());
}

#[tokio::test]
async fn only_the_super_administrator_signs_in_as_someone_else() {
    let w = world().await;
    let path = |id: i64| format!("/api/v1/users/{id}/impersonate");
    // Not an administrator.
    let r = w.ada.post_empty(&path(w.ann_id)).await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    let r = w.ann.post_empty(&path(w.ada_id)).await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    // Not themself.
    let r = w.root.post_empty(&path(w.root_id)).await;
    assert_eq!((r.status, r.code()), (409, "user.impersonate_self"));
    assert_eq!(r.body["message"], "You can't sign in as yourself.");
    // Not someone disabled, or no one.
    let (_, cat_id) = w.t.user(&w.root, "cat", "user").await;
    let r = w
        .root
        .patch(
            &format!("/api/v1/users/{cat_id}"),
            json!({"disabled": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = w.root.post_empty(&path(cat_id)).await;
    assert_eq!((r.status, r.code()), (409, "user.impersonate_disabled"));
    let r = w.root.post_empty(&path(999_999)).await;
    assert_eq!(r.status, 404);
    // Not with an API token.
    let (token, hash, _) = icv_server::auth::new_api_token();
    let own = w.t.account(w.root_id, "root-photos");
    w.t.catalog
        .writer()
        .unwrap()
        .create_api_token(
            &Actor::user(UserId::new(w.root_id)),
            &NewApiToken {
                name: "x",
                token_hash: &hash,
                hint: None,
                scopes: &[TokenScope::CatalogRead],
                accounts: &[AccountId::new(own)],
                namespace: None,
                expires_at: None,
            },
            0,
        )
        .unwrap();
    let tc = w.t.client();
    let r = tc
        .raw(
            tc.request(Method::POST, &path(w.ann_id))
                .bearer_auth(token.as_str()),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.token_not_accepted"));
    // Not again while signed in as someone: back first.
    let c = as_user(&w, w.ann_id).await;
    let r = c.post_empty(&path(w.ada_id)).await;
    assert_eq!((r.status, r.code()), (403, "auth.impersonating"));
    assert_eq!(r.body["args"]["name"], "ann");
    assert_eq!(c.get("/api/v1/me").await.body["username"], "ann");
    // None of the refusals began anything.
    let started = audit(&w.ada, "action=auth.impersonation_start").await;
    assert_eq!(started.len(), 1);
}

#[tokio::test]
async fn the_session_becomes_theirs_and_back_and_the_log_names_both() {
    let w = world().await;
    let before = w.ada.get(&format!("/api/v1/users/{}", w.ann_id)).await.body;
    // A notification for ann, unread.
    w.t.catalog
        .writer()
        .unwrap()
        .set_account_status(
            AccountId::new(w.a),
            AccountStatus::NeedsReauth,
            Some("signed out"),
            0,
        )
        .unwrap();
    // (Syncs the scheduler tries meanwhile may add their own; this one is
    // followed by its id.)
    let notes = |c: &Client| {
        let c = c.clone();
        async move {
            let r = c.get("/api/v1/notifications").await;
            assert_eq!(r.status, 200, "{}", r.text);
            r.body["items"].as_array().unwrap().clone()
        }
    };
    let reauth = notes(&w.ann)
        .await
        .into_iter()
        .find(|n| n["code"] == "account.needs_reauth")
        .unwrap();
    assert!(reauth["readAt"].is_null());
    let unread = |items: &[Value]| {
        items
            .iter()
            .find(|n| n["id"] == reauth["id"])
            .is_some_and(|n| n["readAt"].is_null())
    };

    let r = w
        .root
        .post_empty(&format!("/api/v1/users/{}/impersonate", w.ann_id))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // The cookie does not change.
    assert!(r.header("set-cookie").is_none());
    let s = w.root.get("/api/v1/session").await.body;
    assert_eq!(s["state"], "authenticated");
    assert_eq!(s["user"]["id"], w.ann_id.to_string());
    assert_eq!(s["user"]["role"], "user");
    assert_eq!(s["impersonator"]["id"], w.root_id.to_string());
    assert_eq!(s["impersonator"]["displayName"], "Root");
    assert!(s["actingSince"].is_string());
    assert!(s["restriction"].is_null());
    assert_eq!(w.root.get("/api/v1/me").await.body["username"], "ann");
    let whoami = w.root.get("/api/v1/whoami").await.body;
    assert_eq!(whoami["accounts"], json!([w.a.to_string()]));
    // The notifications are hers, read only when marked.
    assert!(unread(&notes(&w.root).await));
    // An audited change as ann.
    let r = w
        .root
        .patch(
            &format!("/api/v1/accounts/{}", w.a),
            json!({"name": "renamed"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // Back.
    let r = w.root.delete("/api/v1/session/impersonation").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["user"]["username"], "root");
    assert!(r.body["impersonator"].is_null());
    assert!(r.body["actingSince"].is_null());
    // Going back again is nothing.
    let r = w.root.delete("/api/v1/session/impersonation").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(w.root.get("/api/v1/me").await.body["username"], "root");

    // The log: the start, the change by root as ann, the end.
    let changed = audit(&w.ada, "action=account.update").await;
    assert_eq!(changed.len(), 1);
    let e = &changed[0];
    assert_eq!(e["actorUserId"], w.root_id.to_string());
    assert_eq!(e["actorName"], "root");
    assert_eq!(e["actingAsUserId"], w.ann_id.to_string());
    assert_eq!(e["actingAsName"], "ann");
    let mine = audit(&w.ada, &format!("actingAs={}", w.ann_id)).await;
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0]["action"], "account.update");
    let started = audit(&w.ada, "action=auth.impersonation_start").await;
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["actorName"], "root");
    assert_eq!(started[0]["targetId"], w.ann_id.to_string());
    assert!(started[0]["actingAsUserId"].is_null());
    assert_eq!(started[0]["message"], "{actor} signed in as {target}.");
    assert_eq!(started[0]["args"]["target"], "ann");
    let ended = audit(&w.ada, "action=auth.impersonation_end").await;
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0]["detail"]["reason"], "stopped");
    assert_eq!(
        ended[0]["message"],
        "{actor} stopped signing in as {target}."
    );
    assert_eq!(ended[0]["args"]["actor"], "root");
    // Every entry of root's in between names ann.
    let id = |e: &Value| e["id"].as_str().unwrap().parse::<i64>().unwrap();
    let (from, to) = (id(&started[0]), id(&ended[0]));
    let between: Vec<Value> = audit(&w.ada, &format!("actor={}", w.root_id))
        .await
        .into_iter()
        .filter(|e| id(e) > from && id(e) < to)
        .collect();
    assert!(!between.is_empty());
    assert!(
        between.iter().all(|e| e["actingAsName"] == "ann"),
        "{between:?}"
    );
    // The "who" filter: ann's own entries (her sign-in when the world was
    // made), what was done as her, and where it began and ended; root's
    // own entries are not hers.
    let actions = |items: Vec<Value>| -> Vec<String> {
        items
            .iter()
            .map(|e| e["action"].as_str().unwrap().to_owned())
            .collect()
    };
    let (ann_s, root_s) = (json!(w.ann_id.to_string()), json!(w.root_id.to_string()));
    let ann_log = audit(&w.ada, &format!("person={}", w.ann_id)).await;
    for a in [
        "auth.impersonation_end",
        "account.update",
        "auth.impersonation_start",
        "auth.sign_in",
    ] {
        assert!(ann_log.iter().any(|e| e["action"] == a), "{a}: {ann_log:?}");
    }
    assert!(
        ann_log.iter().all(|e| e["actorUserId"] == ann_s
            || e["actingAsUserId"] == ann_s
            || e["targetId"] == ann_s),
        "{ann_log:?}"
    );
    assert!(
        ann_log
            .iter()
            .filter(|e| e["actorUserId"] == root_s)
            .all(|e| e["actingAsUserId"] == ann_s
                || e["action"]
                    .as_str()
                    .unwrap()
                    .starts_with("auth.impersonation_")),
        "{ann_log:?}"
    );
    // Root's: also what he did as ann.
    let root_log = actions(audit(&w.ada, &format!("person={}", w.root_id)).await);
    assert!(
        root_log.contains(&"account.update".to_owned()),
        "{root_log:?}"
    );
    assert!(root_log.contains(&"user.create".to_owned()), "{root_log:?}");
    // The kind: only the stretch, from its beginning to its end.
    assert_eq!(
        actions(audit(&w.ada, "acting=true").await),
        [
            "auth.impersonation_end",
            "account.update",
            "auth.impersonation_start"
        ]
    );
    let rest = actions(audit(&w.ada, "acting=false").await);
    assert!(
        !rest
            .iter()
            .any(|a| a.starts_with("auth.impersonation_") || a == "account.update"),
        "{rest:?}"
    );
    assert!(rest.contains(&"user.create".to_owned()), "{rest:?}");
    // Together: the times someone was signed in as ann.
    assert_eq!(
        audit(&w.ada, &format!("person={}&acting=true", w.ann_id))
            .await
            .len(),
        3
    );
    assert!(
        audit(&w.ada, &format!("person={}&acting=true", w.ada_id))
            .await
            .is_empty()
    );
    let r = w.ada.get("/api/v1/audit?acting=maybe").await;
    assert_eq!(
        (r.status, r.code()),
        (422, "validation.failed"),
        "{}",
        r.text
    );

    // Ann sees no trace: no notification, the same read state, the same
    // last sign-in.
    let mine = notes(&w.ann).await;
    assert!(unread(&mine));
    assert!(
        mine.iter().all(|n| {
            let code = n["code"].as_str().unwrap();
            code.starts_with("account.") || code.starts_with("sync.")
        }),
        "{mine:?}"
    );
    let after = w.ada.get(&format!("/api/v1/users/{}", w.ann_id)).await.body;
    assert_eq!(after["lastLoginAt"], before["lastLoginAt"]);
    let creds =
        w.t.catalog
            .reader()
            .unwrap()
            .user_credentials("ann")
            .unwrap()
            .unwrap();
    assert_eq!(creds.failed_logins, 0);
}

#[tokio::test]
async fn the_persons_own_restrictions_do_not_apply() {
    let w = world().await;
    // Cat must choose a new password first.
    let r = w
        .root
        .post(
            "/api/v1/users",
            json!({"username": "cat", "displayName": "cat", "role": "user", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.body["user"]["mustChangePassword"], true);
    let cat_id: i64 = r.body["user"]["id"].as_str().unwrap().parse().unwrap();
    let c = as_user(&w, cat_id).await;
    let s = c.get("/api/v1/session").await.body;
    assert!(s["restriction"].is_null(), "{s}");
    assert_eq!(c.get("/api/v1/accounts").await.status, 200);
    // Her password is hers to change, not now.
    let r = c
        .post(
            "/api/v1/me/password",
            json!({"currentPassword": PASSWORD, "newPassword": "a brand new pass phrase"}),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.impersonating"));
}

#[tokio::test]
async fn the_hidden_area_takes_the_super_administrators_own_password() {
    let w = world().await;
    // Root's own opening closes when signing in as someone.
    elevate(&w.root).await;
    let r = w
        .root
        .post_empty(&format!("/api/v1/users/{}/impersonate", w.ann_id))
        .await;
    assert!(r.body["elevatedUntil"].is_null(), "{}", r.text);
    // Ann's password is not the one.
    let r = w
        .root
        .post("/api/v1/session/elevate", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "auth.password_incorrect"
    );
    let reader = w.t.catalog.reader().unwrap();
    assert_eq!(
        reader
            .user_credentials("ann")
            .unwrap()
            .unwrap()
            .failed_logins,
        0
    );
    assert_eq!(
        reader
            .user_credentials("root")
            .unwrap()
            .unwrap()
            .failed_logins,
        1
    );
    drop(reader);
    // Root's is.
    elevate(&w.root).await;
    let s = w.root.get("/api/v1/session").await.body;
    assert!(s["elevatedUntil"].is_string());
    assert_eq!(s["user"]["username"], "ann");
    // Going back closes it.
    let r = w.root.delete("/api/v1/session/impersonation").await;
    assert!(r.body["elevatedUntil"].is_null(), "{}", r.text);
}

#[tokio::test]
async fn it_ends_after_an_hour_without_activity() {
    let w = world().await;
    let c = as_user(&w, w.ann_id).await;
    // What the website asks by itself is no activity.
    w.t.advance(Duration::from_secs(30 * 60));
    assert_eq!(c.get("/api/v1/notifications").await.status, 200);
    assert_eq!(c.get("/api/v1/attention").await.status, 200);
    assert_eq!(
        c.get("/api/v1/session").await.body["user"]["username"],
        "ann"
    );
    w.t.advance(Duration::from_secs(31 * 60));
    // The request that finds it over is refused: it was meant for ann.
    let r = c.get("/api/v1/accounts").await;
    assert_eq!((r.status, r.code()), (409, "auth.user_changed"));
    assert_eq!(r.body["args"]["name"], "Root");
    assert_eq!(r.body["args"]["reason"], "idle");
    let s = c.get("/api/v1/session").await.body;
    assert_eq!(s["user"]["username"], "root");
    assert!(s["impersonator"].is_null());
    assert_eq!(c.get("/api/v1/accounts").await.status, 200);
    assert_eq!(ends(&w.ada).await, ["idle"]);
    let e = &audit(&w.ada, "action=auth.impersonation_end").await[0];
    assert_eq!(e["detail"]["minutes"], 60);
    assert_eq!(e["args"]["minutes"], 60);

    // Activity keeps it going.
    let c = as_user(&w, w.ann_id).await;
    w.t.advance(Duration::from_secs(30 * 60));
    let seen = || async {
        w.t.catalog
            .reader()
            .unwrap()
            .sessions(UserId::new(w.root_id))
            .unwrap()
            .iter()
            .filter_map(|s| s.acting_seen_at)
            .max()
    };
    let started = seen().await.unwrap();
    assert_eq!(c.get("/api/v1/accounts").await.status, 200);
    assert!(
        eventually(PATIENCE, || async { seen().await.unwrap() > started }).await,
        "the activity was never recorded"
    );
    w.t.advance(Duration::from_secs(31 * 60));
    assert_eq!(c.get("/api/v1/me").await.body["username"], "ann");
    assert_eq!(ends(&w.ada).await, ["idle"]);
}

#[tokio::test]
async fn it_ends_with_the_session() {
    // Signed out.
    let w = world().await;
    let c = as_user(&w, w.ann_id).await;
    elevate(&c).await;
    assert_eq!(c.delete("/api/v1/session").await.status, 204);
    assert_eq!(ends(&w.ada).await, ["signed_out"]);
    let out = audit(&w.ada, "action=auth.sign_out").await;
    assert_eq!(out[0]["actorName"], "root");
    assert_eq!(out[0]["targetId"], w.root_id.to_string());
    assert!(out[0]["actingAsUserId"].is_null());

    // Expired.
    let w = world_with(|o| o.sessions.idle = Duration::from_secs(20 * 60)).await;
    let c = as_user(&w, w.ann_id).await;
    w.t.advance(Duration::from_secs(21 * 60));
    let r = c.get("/api/v1/me").await;
    assert_eq!((r.status, r.code()), (401, "auth.unauthenticated"));
    // The administrator's own session went idle too; a new one reads the
    // log.
    let ada = w.t.client();
    ada.sign_in("ada", PASSWORD).await;
    assert_eq!(ends(&ada).await, ["session_expired"]);
}

#[tokio::test]
async fn it_ends_when_the_person_or_the_role_goes() {
    // Ann is disabled.
    let w = world().await;
    let c = as_user(&w, w.ann_id).await;
    elevate(&c).await;
    let r = w
        .ada
        .patch(
            &format!("/api/v1/users/{}", w.ann_id),
            json!({"disabled": true}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(ends(&w.ada).await, ["user_disabled"]);
    // A page still showing ann says so, and nothing is done.
    let r = c
        .raw(
            c.request(Method::GET, "/api/v1/accounts")
                .header("x-session-user", w.ann_id.to_string()),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "auth.user_changed"));
    assert_eq!(r.body["args"]["reason"], "user_disabled");
    let s = c.get("/api/v1/session").await.body;
    assert_eq!(s["user"]["username"], "root");
    assert!(s["elevatedUntil"].is_null(), "{s}");
    let e = &audit(&w.ada, "action=auth.impersonation_end").await[0];
    assert_eq!(
        e["message"],
        "{actor} stopped signing in as {target}: the user was disabled."
    );

    // Someone is deleted (who owns no account).
    let w = world().await;
    let (_, dan_id) = w.t.user(&w.root, "dan", "user").await;
    let c = as_user(&w, dan_id).await;
    elevate(&c).await;
    let r = w.ada.delete(&format!("/api/v1/users/{dan_id}")).await;
    assert!(r.status < 300, "{}", r.text);
    assert_eq!(ends(&w.ada).await, ["user_deleted"]);
    let e = &audit(&w.ada, "action=auth.impersonation_end").await[0];
    assert_eq!(e["args"]["target"], "dan");
    let r = c
        .raw(
            c.request(Method::GET, "/api/v1/accounts")
                .header("x-session-user", dan_id.to_string()),
        )
        .await;
    assert_eq!(
        (r.status, r.code(), r.body["args"]["reason"].clone()),
        (409, "auth.user_changed", json!("user_deleted"))
    );
    let s = c.get("/api/v1/session").await.body;
    assert_eq!(s["user"]["username"], "root");
    assert!(s["elevatedUntil"].is_null(), "{s}");

    // The role moves on.
    let w = world().await;
    let c = as_user(&w, w.ann_id).await;
    elevate(&c).await;
    let r = w
        .root
        .post(
            "/api/v1/super-admin/transfer",
            json!({"userId": w.ada_id.to_string(), "password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(ends(&w.ada).await, ["role_transferred"]);
    let r = c
        .raw(
            c.request(Method::GET, "/api/v1/accounts")
                .header("x-session-user", w.ann_id.to_string()),
        )
        .await;
    assert_eq!(
        (r.status, r.code(), r.body["args"]["reason"].clone()),
        (409, "auth.user_changed", json!("role_transferred"))
    );
    let s = c.get("/api/v1/session").await.body;
    assert_eq!(s["user"]["username"], "root");
    assert_eq!(s["user"]["role"], "admin");
    assert!(s["impersonator"].is_null());
    assert!(s["elevatedUntil"].is_null(), "{s}");
}

#[tokio::test]
async fn a_page_made_for_someone_else_is_refused() {
    let w = world().await;
    let mine = |c: &Client, who: i64| {
        c.request(Method::GET, "/api/v1/accounts")
            .header("x-session-user", who.to_string())
    };
    // Another tab of root's still shows root's own pages.
    let c = as_user(&w, w.ann_id).await;
    let r = c.raw(mine(&c, w.root_id)).await;
    assert_eq!((r.status, r.code()), (409, "auth.user_changed"));
    assert_eq!(r.body["args"]["name"], "ann");
    assert_eq!(r.body["args"]["reason"], "started");
    assert_eq!(c.raw(mine(&c, w.ann_id)).await.status, 200);
    // The session, signing out and going back work whoever it is.
    let r = c
        .raw(
            c.request(Method::GET, "/api/v1/session")
                .header("x-session-user", w.root_id.to_string()),
        )
        .await;
    assert_eq!(r.status, 200);
    let r = c
        .raw(
            c.request(Method::DELETE, "/api/v1/session/impersonation")
                .header("x-session-user", w.ann_id.to_string()),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(c.raw(mine(&c, w.root_id)).await.status, 200);
    // A tab still showing ann hears that root went back (in another tab).
    let reason = |c: &Client, who: i64| {
        let c = c.clone();
        let req = mine(&c, who);
        async move {
            let r = c.raw(req).await;
            assert_eq!(
                (r.status, r.code()),
                (409, "auth.user_changed"),
                "{}",
                r.text
            );
            r.body["args"]["reason"].clone()
        }
    };
    assert_eq!(reason(&c, w.ann_id).await, "stopped");
    // Signing in again in the same browser ends it too.
    let r = c
        .post_empty(&format!("/api/v1/users/{}/impersonate", w.ann_id))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    c.sign_in("root", ROOT_PASSWORD).await;
    assert_eq!(reason(&c, w.ann_id).await, "signed_out");
    // Anything else has no reason: here a page of ada's.
    assert_eq!(reason(&c, w.ada_id).await, Value::Null);
    // Someone else signing in in this browser: a page of root's has no
    // reason either.
    c.sign_in("ada", PASSWORD).await;
    assert_eq!(reason(&c, w.root_id).await, Value::Null);
}

#[tokio::test]
async fn beginning_needs_a_recent_confirmation() {
    let w = world().await;
    let to = |id: i64| format!("/api/v1/users/{id}/impersonate");
    let back = || async {
        let r = w.root.delete("/api/v1/session/impersonation").await;
        assert_eq!(r.status, 200, "{}", r.text);
        assert!(r.body["impersonator"].is_null());
        r
    };
    // Signing in is a confirmation, while it is recent.
    let s = w.root.get("/api/v1/session").await.body;
    assert!(s["confirmedAt"].is_string(), "{s}");
    assert_eq!(s["confirmedWith"], "password");
    // The sign-in was long ago: nothing begins without a confirmation.
    w.t.advance(Duration::from_secs(16 * 60));
    let s = w.root.get("/api/v1/session").await.body;
    assert!(
        s["confirmedAt"].is_null() && s["confirmedWith"].is_null(),
        "{s}"
    );
    let r = w.root.post_empty(&to(w.ann_id)).await;
    assert_eq!(
        (r.status, r.code()),
        (403, "auth.reauth_required"),
        "{}",
        r.text
    );
    assert_eq!(r.body["message"], "Enter your password again to continue.");
    assert!(w.root.get("/api/v1/session").await.body["impersonator"].is_null());
    // A wrong password counts towards the lock and is written down.
    let r = w
        .root
        .post(&to(w.ann_id), json!({"password": "wrong"}))
        .await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "auth.password_incorrect"
    );
    let creds =
        w.t.catalog
            .reader()
            .unwrap()
            .user_credentials("root")
            .unwrap()
            .unwrap();
    assert_eq!(creds.failed_logins, 1);
    let failed = audit(&w.ada, "action=auth.password_confirm_failed").await;
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["targetId"], w.root_id.to_string());
    assert!(
        audit(&w.ada, "action=auth.impersonation_start")
            .await
            .is_empty()
    );
    // The password in the request itself: in one step.
    let r = w
        .root
        .post(&to(w.ann_id), json!({"password": ROOT_PASSWORD}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["user"]["id"], w.ann_id.to_string());
    assert_eq!(r.body["impersonator"]["id"], w.root_id.to_string());
    // It is root's confirmation that the session shows, and it opens
    // nothing: ann's hidden photos still take root's password on their own.
    assert!(r.body["confirmedAt"].is_string(), "{}", r.text);
    assert_eq!(r.body["confirmedWith"], "password");
    assert!(r.body["elevatedUntil"].is_null(), "{}", r.text);
    let hidden = w.root.get("/api/v1/library/assets?area=hidden").await;
    assert_eq!(
        (hidden.status, hidden.code()),
        (403, "auth.reauth_required"),
        "{}",
        hidden.text
    );
    elevate(&w.root).await;
    let hidden = w.root.get("/api/v1/library/assets?area=hidden").await;
    assert_eq!(hidden.status, 200, "{}", hidden.text);
    // Going back never asks; beginning again within the window does not
    // either, as someone else too.
    back().await;
    let r = w.root.post_empty(&to(w.ada_id)).await;
    assert_eq!(r.status, 200, "{}", r.text);
    back().await;
    let r = w.root.post_empty(&to(w.ann_id)).await;
    assert_eq!(r.status, 200, "{}", r.text);
    back().await;
    // After it, asked again.
    w.t.advance(Duration::from_secs(16 * 60));
    let r = w.root.post_empty(&to(w.ann_id)).await;
    assert_eq!((r.status, r.code()), (403, "auth.reauth_required"));

    // Opening the hidden area is a confirmation too. Beginning and going
    // back close the hidden area but leave the window open.
    let r = w
        .root
        .post(
            "/api/v1/session/elevate",
            json!({"password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["elevatedUntil"].is_string());
    assert_eq!(r.body["confirmedWith"], "password");
    w.t.advance(Duration::from_secs(10 * 60));
    let r = w.root.post_empty(&to(w.ann_id)).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.body["elevatedUntil"].is_null(), "{}", r.text);
    // The hidden area stays closed meanwhile; opening it is root's own
    // password, as ever.
    assert!(w.root.get("/api/v1/session").await.body["elevatedUntil"].is_null());
    let r = back().await;
    assert!(r.body["elevatedUntil"].is_null(), "{}", r.text);
    let r = w.root.post_empty(&to(w.ada_id)).await;
    assert_eq!(r.status, 200, "{}", r.text);
    back().await;
    w.t.advance(Duration::from_secs(6 * 60));
    let r = w.root.post_empty(&to(w.ann_id)).await;
    assert_eq!((r.status, r.code()), (403, "auth.reauth_required"));
    assert_eq!(
        audit(&w.ada, "action=auth.impersonation_start").await.len(),
        5
    );
}

#[tokio::test]
async fn beginning_takes_a_passkey_too() {
    use icv_testkit::webauthn::{Alg, Authenticator};
    let w = world().await;
    let boss = w.t.localhost_client();
    boss.sign_in("root", ROOT_PASSWORD).await;
    let mut a = Authenticator::new(&boss.base);
    let r = boss.post_empty("/api/v1/me/passkeys/options").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let credential = a.create(&r.body, Alg::Es256);
    let r = boss
        .post(
            "/api/v1/me/passkeys",
            json!({"name": "Laptop", "credential": credential}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    w.t.advance(Duration::from_secs(16 * 60));
    let to = format!("/api/v1/users/{}/impersonate", w.ann_id);
    let r = boss.post_empty(&to).await;
    assert_eq!((r.status, r.code()), (403, "auth.reauth_required"));
    let o = boss.post_empty("/api/v1/session/elevate/options").await;
    assert_eq!(o.status, 200, "{}", o.text);
    let r = boss.post(&to, json!({"passkey": a.get(&o.body, 0)})).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["impersonator"]["id"], w.root_id.to_string());
    assert!(r.body["elevatedUntil"].is_null());
    assert_eq!(r.body["confirmedWith"], "passkey");
    let used = audit(&w.ada, "action=auth.elevate").await;
    assert_eq!(used[0]["detail"]["method"], "passkey");
    // Back, and again within the window without asking.
    let r = boss.delete("/api/v1/session/impersonation").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = boss.post_empty(&to).await;
    assert_eq!(r.status, 200, "{}", r.text);
}

const PW: &str = "apple password 1";

#[tokio::test]
async fn signed_in_as_someone_the_rest_works_as_theirs() {
    let fake = Fake::start();
    library::populate(&fake, 0, 12);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    fake.add_apple_account(AppleAccount::new("ann2@example.invalid", PW));
    let t = TestServer::with_fake_media(&fake, media_without_tools(), |_| {}).await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let a = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    sync_now(&ann, &a).await;
    settled(&ann, &a, "ok").await;
    let ids: Vec<String> = ann.get("/api/v1/library/assets?limit=500").await.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect();
    assert!(ids.len() >= 4);

    let c = t.client();
    c.sign_in("root", ROOT_PASSWORD).await;
    let r = c
        .post_empty(&format!("/api/v1/users/{ann_id}/impersonate"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // A stream opened as ann ends when the session is someone else.
    let res = c
        .request(Method::GET, "/api/v1/events")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let mut stream = Box::pin(res.bytes_stream());

    // Her settings.
    let r = c
        .patch("/api/v1/me/preferences", json!({"theme": "dark"}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // Syncing now.
    sync_now(&c, &a).await;
    settled(&c, &a, "ok").await;
    // Removing from the vault.
    let r = c
        .post("/api/v1/library/remove", json!({"ids": [ids[0].clone()]}))
        .await;
    assert!(r.status < 300, "{}", r.text);
    // Linking another Apple ID begins.
    let r = c
        .post(
            "/api/v1/apple/sessions",
            json!({"appleId": "ann2@example.invalid", "password": PW}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let flow = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(
        c.get(&format!("/api/v1/apple/sessions/{flow}"))
            .await
            .status,
        200
    );
    // A download of hers.
    let r = c
        .post(
            "/api/v1/library/downloads",
            json!({"ids": [ids[1].clone()]}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let ticket = r.body["url"].as_str().unwrap().to_owned();
    // Not ann's own, though.
    assert_eq!(ann.get(&ticket).await.status, 404);

    // The log names root as ann for each.
    let removed = audit(&root, "action=assets.trash").await;
    assert_eq!(removed[0]["actorName"], "root");
    assert_eq!(removed[0]["actingAsName"], "ann");
    // Anywhere else it is ann's doing, as she sees it herself: who started
    // the sync, who removed the photo.
    let runs = ann.get(&format!("/api/v1/accounts/{a}/runs")).await.body;
    let manual: Vec<&Value> = runs["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["cause"] == "manual")
        .collect();
    assert_eq!(manual.len(), 2, "{runs}");
    assert!(
        manual.iter().all(|r| r["startedBy"]["username"] == "ann"),
        "{runs}"
    );
    let trash = ann
        .get("/api/v1/library/assets?area=trash&order=removed")
        .await
        .body;
    assert_eq!(trash["items"][0]["id"], json!(ids[0]), "{trash}");
    assert_eq!(trash["items"][0]["trashedBy"]["username"], "ann", "{trash}");
    let text = format!("{runs}{trash}");
    assert!(!text.contains("root") && !text.contains("Root"), "{text}");

    let r = c.delete("/api/v1/session/impersonation").await;
    assert_eq!(r.status, 200, "{}", r.text);
    // What was begun as ann is gone with it.
    assert_eq!(c.get(&ticket).await.status, 404);
    let r = c.get(&format!("/api/v1/apple/sessions/{flow}")).await;
    assert_eq!((r.status, r.code()), (410, "link.session_expired"));
    let r = c
        .post_empty(&format!("/api/v1/users/{ann_id}/impersonate"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(c.get(&ticket).await.status, 404);
    // The stream ended.
    use futures_util::StreamExt;
    let end = tokio::time::timeout(PATIENCE, async {
        while let Some(Ok(_)) = stream.next().await {}
    })
    .await;
    assert!(end.is_ok(), "the stream did not end");
}
