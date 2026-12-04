//! Users and roles: what administrators may do, the protections of the
//! super administrator, the transfer of that role.

mod common;

use std::time::Duration;

use common::*;
use icv_catalog::{AccessRole, Actor, UserId};
use serde_json::json;

#[tokio::test]
async fn administrators_manage_users() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (admin, admin_id) = t.user(&root, "ada", "admin").await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let (_bob, bob_id) = t.user(&admin, "bob", "user").await;

    // Names are unique (ignoring case) and checked; the super administrator
    // role is not handed out here.
    let r = admin
        .post(
            "/api/v1/users",
            json!({"username": "ANN", "displayName": "x", "role": "user", "password": PASSWORD}),
        )
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    assert_eq!(r.body["fields"]["username"]["code"], "username.taken");
    let r = admin
        .post(
            "/api/v1/users",
            json!({"username": "eve", "displayName": "x", "role": "super_admin", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.body["fields"]["role"]["code"], "role.invalid");
    let r = admin
        .post(
            "/api/v1/users",
            json!({"username": "e", "displayName": "", "role": "user", "password": ""}),
        )
        .await;
    let fields = r.body["fields"].as_object().unwrap();
    assert_eq!(fields["username"]["code"], "username.invalid");
    assert_eq!(fields["displayName"]["code"], "display_name.required");
    assert_eq!(fields["password"]["code"], "password.required");
    // A short password is the administrator's choice.
    let r = admin
        .post(
            "/api/v1/users",
            json!({"username": "evan", "displayName": "Evan", "role": "user", "password": "ab"}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let eve_id = r.body["user"]["id"].as_str().unwrap().to_owned();
    let r = admin
        .post(
            &format!("/api/v1/users/{eve_id}/password"),
            json!({"password": ""}),
        )
        .await;
    assert_eq!(r.body["fields"]["password"]["code"], "password.required");
    let r = admin
        .post(
            &format!("/api/v1/users/{eve_id}/password"),
            json!({"password": "x"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);

    // Plain users manage nothing.
    let r = ann.get("/api/v1/users").await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    let r = ann
        .post(
            "/api/v1/users",
            json!({"username": "eve", "displayName": "x", "role": "admin", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 403);

    // The list counts each user's accounts.
    let acc = t.account(ann_id, "family");
    t.catalog
        .writer()
        .unwrap()
        .grant_access(
            &Actor::system(),
            icv_catalog::AccountId::new(acc),
            UserId::new(bob_id),
            AccessRole::Viewer,
            0,
        )
        .unwrap();
    let r = admin.get("/api/v1/users").await;
    assert_eq!(r.status, 200);
    let row = |name: &str| {
        r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["username"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(row("ann")["ownedAccounts"], 1);
    assert_eq!(row("ann")["viewableAccounts"], 0);
    assert_eq!(row("bob")["viewableAccounts"], 1);
    assert_eq!(row("root")["role"], "super_admin");
    assert!(row("ann")["id"].is_string());
    let r = admin.get(&format!("/api/v1/users/{bob_id}")).await;
    assert_eq!(r.body["grants"][0]["role"], "viewer");
    assert_eq!(r.body["grants"][0]["accountId"], acc.to_string());
    assert_eq!(r.body["sessions"], 1);

    // Role and name.
    let r = admin
        .patch(
            &format!("/api/v1/users/{ann_id}"),
            json!({"role": "admin", "displayName": "Ann L."}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        (r.body["role"].as_str(), r.body["displayName"].as_str()),
        (Some("admin"), Some("Ann L."))
    );
    // The change counts at once.
    assert_eq!(ann.get("/api/v1/users").await.status, 200);
    admin
        .patch(&format!("/api/v1/users/{ann_id}"), json!({"role": "user"}))
        .await;
    assert_eq!(ann.get("/api/v1/users").await.status, 403);

    // Disabling signs out and keeps out.
    let r = admin
        .patch(
            &format!("/api/v1/users/{ann_id}"),
            json!({"disabled": true}),
        )
        .await;
    assert_eq!(r.body["disabled"], true);
    assert_eq!(ann.get("/api/v1/me").await.status, 401);
    let c = t.client();
    let r = c
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": PASSWORD}),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.account_disabled"));
    admin
        .patch(
            &format!("/api/v1/users/{ann_id}"),
            json!({"disabled": false}),
        )
        .await;
    c.sign_in("ann", PASSWORD).await;

    // Administrators cannot remove themselves.
    for (body, path) in [
        (
            Some(json!({"role": "user"})),
            format!("/api/v1/users/{admin_id}"),
        ),
        (
            Some(json!({"disabled": true})),
            format!("/api/v1/users/{admin_id}"),
        ),
        (None, format!("/api/v1/users/{admin_id}")),
    ] {
        let r = match body {
            Some(b) => admin.patch(&path, b).await,
            None => admin.delete(&path).await,
        };
        assert_eq!(
            (r.status, r.code()),
            (409, "user.cannot_change_self"),
            "{path}"
        );
    }

    // A reset password signs the user out and is asked to be changed.
    let r = admin
        .post(&format!("/api/v1/users/{bob_id}/password"), json!({}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let made = r.body["generatedPassword"].as_str().unwrap().to_owned();
    let bob = t.client();
    let r = bob.sign_in("bob", &made).await;
    assert_eq!(r.body["restriction"], "auth.password_change_required");
    let r = admin
        .delete(&format!("/api/v1/users/{bob_id}/sessions"))
        .await;
    assert_eq!(r.body["count"], 1);
    assert_eq!(bob.get("/api/v1/me").await.status, 401);

    // Deleting.
    let r = admin.delete(&format!("/api/v1/users/{bob_id}")).await;
    assert_eq!(r.status, 204);
    assert_eq!(
        admin.get(&format!("/api/v1/users/{bob_id}")).await.status,
        404
    );
    assert_eq!(
        admin
            .delete(&format!("/api/v1/users/{bob_id}"))
            .await
            .status,
        404
    );
    assert_eq!(
        admin.get("/api/v1/users/not-a-number").await.code(),
        "not_found"
    );

    // Everything above is in the audit log, with who and from where.
    let r = root.get("/api/v1/audit?limit=500").await;
    let actions: Vec<&str> = r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    for a in [
        "user.create",
        "user.role",
        "user.update",
        "user.disable",
        "user.enable",
        "user.password_reset",
        "auth.sessions_revoke",
        "user.delete",
        "auth.sign_in",
    ] {
        assert!(actions.contains(&a), "{a} missing in {actions:?}");
    }
    let by_admin = root
        .get(&format!(
            "/api/v1/audit?actor={admin_id}&action=user.delete"
        ))
        .await;
    let e = &by_admin.body["items"][0];
    assert_eq!(
        (e["actorName"].as_str(), e["ip"].as_str()),
        (Some("ada"), Some("127.0.0.1"))
    );
    assert_eq!(e["message"], "{actor} deleted the user {target}.");
    assert_eq!(e["args"]["actor"], "ada");
    // Every entry has a summary with all its placeholders filled.
    for e in r.body["items"].as_array().unwrap() {
        let msg = e["message"].as_str().unwrap();
        for p in msg.split('{').skip(1).map(|x| x.split('}').next().unwrap()) {
            assert!(e["args"].get(p).is_some(), "{msg}: {p} missing");
        }
    }
    // Paging.
    let p1 = root.get("/api/v1/audit?limit=2").await;
    let before = p1.body["nextBefore"].as_str().unwrap().to_owned();
    let p2 = root
        .get(&format!("/api/v1/audit?limit=2&before={before}"))
        .await;
    assert!(
        p2.body["items"][0]["id"]
            .as_str()
            .unwrap()
            .parse::<i64>()
            .unwrap()
            < before.parse::<i64>().unwrap()
    );
}

/// The actions and times of a page of the audit log, newest first.
async fn audit_page(c: &Client, query: &str) -> (Vec<String>, Vec<String>, Option<String>) {
    let r = c.get(&format!("/api/v1/audit?{query}")).await;
    assert_eq!(r.status, 200, "{query}: {}", r.text);
    let items = r.body["items"].as_array().unwrap();
    let field = |k: &str| {
        items
            .iter()
            .map(|e| e[k].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let next = r.body["nextBefore"].as_str().map(str::to_owned);
    (field("action"), field("at"), next)
}

#[tokio::test]
async fn the_audit_log_filters_by_kinds_of_action_and_by_time() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    // Ten minutes apart: the setup (root and its completion); a new user
    // and their sign-in; a failed sign-in.
    t.advance(Duration::from_secs(600));
    let (_ann, ann_id) = t.user(&root, "ann", "user").await;
    t.advance(Duration::from_secs(600));
    let r = t
        .client()
        .post(
            "/api/v1/session",
            json!({"username": "ann", "password": "not the password"}),
        )
        .await;
    assert_eq!(r.status, 401);
    let rc = &root;
    let actions = |q: &'static str| async move { audit_page(rc, q).await.0 };

    // A kind: every action of a group, ending at its dot.
    assert_eq!(
        actions("action=auth.*").await,
        ["auth.sign_in_failed", "auth.sign_in"]
    );
    assert_eq!(
        actions("action=user.*,setup.*").await,
        ["user.create", "setup.complete", "user.create"]
    );
    assert_eq!(
        actions("action=token.*,integration.*").await,
        Vec::<String>::new()
    );
    assert_eq!(
        actions("action=auth.*,user.create").await,
        [
            "auth.sign_in_failed",
            "auth.sign_in",
            "user.create",
            "user.create"
        ]
    );
    assert!(actions("action=aut.*").await.is_empty());
    // A single action stays exact.
    assert_eq!(actions("action=auth.sign_in").await, ["auth.sign_in"]);
    assert_eq!(
        actions("action=user.create").await,
        ["user.create", "user.create"]
    );
    assert!(actions("action=auth").await.is_empty());
    // With who did it.
    let ann = audit_page(&root, &format!("action=auth.*,setup.*&actor={ann_id}")).await;
    assert_eq!(ann.0, ["auth.sign_in"]);
    assert!(
        audit_page(&root, "action=auth.*&account=999")
            .await
            .0
            .is_empty()
    );

    // `since`: at or after a moment, in any offset.
    let (all, at, _) = audit_page(&root, "").await;
    let created = &at[all.iter().position(|a| a == "user.create").unwrap()];
    let (since, _, _) = audit_page(&root, &format!("since={created}")).await;
    assert_eq!(
        since,
        ["auth.sign_in_failed", "auth.sign_in", "user.create"]
    );
    let ms = icv_server::util::parse_rfc3339(created).unwrap();
    let later = icv_server::util::rfc3339(ms + 1);
    let (after, _, _) = audit_page(&root, &format!("since={later}")).await;
    assert!(!after.contains(&"user.create".to_owned()), "{after:?}");
    assert!(after.contains(&"auth.sign_in_failed".to_owned()));
    // The same moment written with an offset (`+` encoded in a query).
    let offset = format!(
        "{}%2B08:00",
        icv_server::util::rfc3339(ms + 8 * 3_600_000).trim_end_matches('Z')
    );
    assert_eq!(audit_page(&root, &format!("since={offset}")).await.0, since);
    // With a kind, and page by page.
    let (p1, _, next) = audit_page(
        &root,
        &format!("action=auth.*,user.*&since={created}&limit=2"),
    )
    .await;
    assert_eq!(p1, ["auth.sign_in_failed", "auth.sign_in"]);
    let next = next.unwrap();
    let (p2, _, end) = audit_page(
        &root,
        &format!("action=auth.*,user.*&since={created}&limit=2&before={next}"),
    )
    .await;
    assert_eq!((p2, end), (vec!["user.create".to_owned()], None));
    let (gone, _, _) = audit_page(&root, &format!("action=setup.*&since={created}")).await;
    assert!(gone.is_empty());

    // What does not parse is refused on its field.
    for (query, fields) in [
        ("since=yesterday", &["since"][..]),
        ("since=", &["since"]),
        ("since=2026-13-01T00:00:00Z", &["since"]),
        ("action=", &["action"]),
        ("action=auth.*,", &["action"]),
        ("action=,user.*", &["action"]),
        ("action=*", &["action"]),
        ("action=.*", &["action"]),
        ("action=auth*", &["action"]),
        ("action=auth.**", &["action"]),
        ("action=a.*.b", &["action"]),
        ("action=*&since=soon", &["action", "since"]),
    ] {
        let r = root.get(&format!("/api/v1/audit?{query}")).await;
        assert_eq!((r.status, r.code()), (422, "validation.failed"), "{query}");
        let got: Vec<&String> = r.body["fields"].as_object().unwrap().keys().collect();
        assert_eq!(got, fields, "{query}");
        for f in fields {
            assert_eq!(r.body["fields"][f]["code"], "value.invalid", "{query}");
        }
    }
    let many = vec!["user.*"; 51].join(",");
    let r = root.get(&format!("/api/v1/audit?action={many}")).await;
    assert_eq!(r.body["fields"]["action"]["code"], "value.invalid");

    // The API's description lists every parameter, `since` too.
    let doc = t.client().get("/api/v1/openapi.json").await.body;
    let params = doc["paths"]["/api/v1/audit"]["get"]["parameters"]
        .as_array()
        .unwrap();
    for name in ["account", "action", "actor", "since", "before", "limit"] {
        assert!(
            params
                .iter()
                .any(|p| p["name"] == name && p["in"] == "query"),
            "{name}"
        );
    }
}

#[tokio::test]
async fn nobody_else_can_take_over_the_super_administrator() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let root_id = root.get("/api/v1/me").await.body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (admin, _) = t.user(&root, "ada", "admin").await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    // Everyone signed in may know who it is.
    let r = ann.get("/api/v1/super-admin").await;
    assert_eq!(r.body["username"], "root");
    assert_eq!(t.client().get("/api/v1/super-admin").await.status, 401);

    let checks = [
        admin
            .post(
                &format!("/api/v1/users/{root_id}/password"),
                json!({"password": PASSWORD}),
            )
            .await,
        admin.delete(&format!("/api/v1/users/{root_id}/totp")).await,
        admin
            .delete(&format!("/api/v1/users/{root_id}/sessions"))
            .await,
        admin
            .patch(&format!("/api/v1/users/{root_id}"), json!({"role": "user"}))
            .await,
        admin
            .patch(
                &format!("/api/v1/users/{root_id}"),
                json!({"disabled": true}),
            )
            .await,
        admin.delete(&format!("/api/v1/users/{root_id}")).await,
    ];
    for r in &checks {
        assert_eq!(
            (r.status, r.code()),
            (403, "user.super_admin_protected"),
            "{}",
            r.text
        );
    }
    assert_eq!(root.get("/api/v1/me").await.status, 200);
    // Not even the super administrator demotes themself: the role moves by
    // transfer.
    let r = root
        .patch(
            &format!("/api/v1/users/{root_id}"),
            json!({"role": "admin"}),
        )
        .await;
    assert_eq!(r.code(), "user.super_admin_protected");
    // Only the holder transfers.
    let transfer = |to: String, password: &'static str| json!({"userId": to, "password": password});
    let r = admin
        .post(
            "/api/v1/super-admin/transfer",
            transfer(ann_id.to_string(), PASSWORD),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.forbidden"));
    let r = root
        .post(
            "/api/v1/super-admin/transfer",
            transfer(ann_id.to_string(), "wrong one entirely"),
        )
        .await;
    assert_eq!(
        r.body["fields"]["password"]["code"],
        "auth.password_incorrect"
    );
    let r = root
        .post(
            "/api/v1/super-admin/transfer",
            transfer("9999".into(), ROOT_PASSWORD),
        )
        .await;
    assert_eq!(r.status, 404);
    let r = root
        .post(
            "/api/v1/super-admin/transfer",
            transfer(root_id.clone(), ROOT_PASSWORD),
        )
        .await;
    assert_eq!(r.body["fields"]["userId"]["code"], "user.same");
    let r = root
        .post(
            "/api/v1/super-admin/transfer",
            transfer(ann_id.to_string(), ROOT_PASSWORD),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["user"]["role"], "admin");
    assert_eq!(r.body["superAdministrator"]["displayName"], "ann");
    let me = ann.get("/api/v1/me").await;
    assert_eq!(me.body["role"], "super_admin");
    assert_eq!(ann.get("/api/v1/super-admin").await.body["username"], "ann");
    // The former holder is an ordinary administrator now.
    let r = root
        .post(
            "/api/v1/super-admin/transfer",
            transfer(root_id.clone(), ROOT_PASSWORD),
        )
        .await;
    assert_eq!(r.status, 403);
    let r = root
        .post(
            &format!("/api/v1/users/{ann_id}/password"),
            json!({"password": PASSWORD}),
        )
        .await;
    assert_eq!(r.code(), "user.super_admin_protected");
    let r = root
        .get("/api/v1/audit?action=user.super_admin_transfer")
        .await;
    assert_eq!(r.body["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn an_administrator_removes_a_lost_second_factor() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let r = ann.post_empty("/api/v1/me/totp/setup").await;
    let secret = icv_server::totp::decode_secret(r.body["secret"].as_str().unwrap()).unwrap();
    let step = icv_server::totp::step_at(icv_catalog::time::now_ms());
    let r = ann
        .post(
            "/api/v1/me/totp/enable",
            json!({"code": format!("{:06}", icv_server::totp::code_at(&secret, step))}),
        )
        .await;
    assert_eq!(r.status, 200);
    let c = t.client();
    let r = c.sign_in("ann", PASSWORD).await;
    assert_eq!(r.body["state"], "totp_required");
    let r = root.delete(&format!("/api/v1/users/{ann_id}/totp")).await;
    assert_eq!(r.status, 204);
    let d = t.client();
    assert_eq!(
        d.sign_in("ann", PASSWORD).await.body["state"],
        "authenticated"
    );
}

#[tokio::test]
async fn the_last_activity_counts_using_the_website_only() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let root_id: i64 = my_id(&root).await.parse().unwrap();
    let (_ada, ada_id) = t.user(&root, "ada", "admin").await;
    let (ann, ann_id) = t.user(&root, "ann", "user").await;
    let times = |id: i64| {
        let root = root.clone();
        async move {
            let u = root.get(&format!("/api/v1/users/{id}")).await.body;
            (
                u["lastLoginAt"].as_str().unwrap_or("").to_owned(),
                u["lastActiveAt"].as_str().unwrap_or("").to_owned(),
            )
        }
    };
    // Just signed in: the sign-in is the last activity.
    let (login, active) = times(ann_id).await;
    assert!(!login.is_empty());
    assert_eq!(active, login);
    // Using the site counts, without signing in again.
    t.advance(Duration::from_secs(120));
    assert_eq!(ann.get("/api/v1/accounts").await.status, 200);
    assert!(
        eventually(PATIENCE, || async { times(ann_id).await.1 > login }).await,
        "the use was never recorded"
    );
    let (login_after, active) = times(ann_id).await;
    assert_eq!(login_after, login);
    let r = root.get("/api/v1/users").await;
    let ann_key = ann_id.to_string();
    let listed = r.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == ann_key.as_str())
        .unwrap()
        .clone();
    assert_eq!(listed["lastActiveAt"], active.as_str());
    // At most once a minute per session.
    t.advance(Duration::from_secs(30));
    assert_eq!(ann.get("/api/v1/accounts").await.status, 200);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(times(ann_id).await.1, active);
    t.advance(Duration::from_secs(31));
    assert_eq!(ann.get("/api/v1/accounts").await.status, 200);
    assert!(
        eventually(PATIENCE, || async { times(ann_id).await.1 > active }).await,
        "the use a minute later was never recorded"
    );

    // An API token's use does not count.
    let acc = t.account(ada_id, "office");
    let (token, hash, _) = icv_server::auth::new_api_token();
    t.catalog
        .writer()
        .unwrap()
        .create_api_token(
            &Actor::user(UserId::new(ada_id)),
            &icv_catalog::NewApiToken {
                name: "tagger",
                token_hash: &hash,
                hint: None,
                scopes: &[icv_catalog::TokenScope::CatalogRead],
                accounts: &[icv_catalog::AccountId::new(acc)],
                namespace: None,
                expires_at: None,
            },
            0,
        )
        .unwrap();
    let before = times(ada_id).await;
    t.advance(Duration::from_secs(120));
    let tc = t.client();
    let r = tc
        .raw(
            tc.request(reqwest::Method::GET, "/api/v1/whoami")
                .bearer_auth(token.as_str()),
        )
        .await;
    assert_eq!(r.body["kind"], "token");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(times(ada_id).await, before);

    // Nor does the super administrator's signed in as ann: that is the
    // super administrator's own use.
    let ann_before = times(ann_id).await;
    let as_ann = t.client();
    as_ann.sign_in("root", ROOT_PASSWORD).await;
    let r = as_ann
        .post_empty(&format!("/api/v1/users/{ann_id}/impersonate"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    // The session signed in as ann, and when it was last used.
    let acting = || {
        t.catalog
            .reader()
            .unwrap()
            .sessions(UserId::new(root_id))
            .unwrap()
            .into_iter()
            .find(|s| s.acting_as == Some(UserId::new(ann_id)))
            .unwrap()
            .last_seen_at
    };
    let used = acting();
    t.advance(Duration::from_secs(120));
    assert_eq!(as_ann.get("/api/v1/accounts").await.status, 200);
    assert!(
        eventually(PATIENCE, || async { acting() > used }).await,
        "the use was never recorded"
    );
    assert_eq!(times(ann_id).await, ann_before);
    let root_active = t
        .catalog
        .reader()
        .unwrap()
        .user(UserId::new(root_id))
        .unwrap()
        .unwrap()
        .last_active_at;
    assert!(root_active >= Some(used + 120_000));
}
