//! Users and roles: what administrators may do, the protections of the
//! super administrator, the transfer of that role.

mod common;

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

    // Names are unique (ignoring case); the super administrator role is
    // not handed out here.
    let r = admin
        .post(
            "/api/v1/users",
            json!({"username": "ANN", "display_name": "x", "role": "user", "password": PASSWORD}),
        )
        .await;
    assert_eq!((r.status, r.code()), (409, "username_taken"));
    let r = admin
        .post(
            "/api/v1/users",
            json!({"username": "eve", "display_name": "x", "role": "super_admin", "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 422);
    let r = admin
        .post(
            "/api/v1/users",
            json!({"username": "eve", "display_name": "x", "role": "user", "password": "password1234"}),
        )
        .await;
    assert_eq!(r.code(), "weak_password");

    // Plain users manage nothing.
    let r = ann.get("/api/v1/users").await;
    assert_eq!((r.status, r.code()), (403, "forbidden"));
    let r = ann
        .post(
            "/api/v1/users",
            json!({"username": "eve", "display_name": "x", "role": "admin", "password": PASSWORD}),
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
        r.body
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["username"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (
            row("ann")["owned_accounts"].as_u64(),
            row("ann")["viewable_accounts"].as_u64()
        ),
        (Some(1), Some(0))
    );
    assert_eq!(row("bob")["viewable_accounts"], 1);
    assert_eq!(row("root")["role"], "super_admin");
    let r = admin.get(&format!("/api/v1/users/{bob_id}")).await;
    assert_eq!(r.body["grants"][0]["role"], "viewer");
    assert_eq!(r.body["sessions"], 1);

    // Role and name.
    let r = admin
        .patch(
            &format!("/api/v1/users/{ann_id}"),
            json!({"role": "admin", "display_name": "Ann L."}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        (r.body["role"].as_str(), r.body["display_name"].as_str()),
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
    assert_eq!((r.status, r.code()), (403, "account_disabled"));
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
        assert_eq!((r.status, r.code()), (409, "cannot_change_self"), "{path}");
    }

    // A reset password signs the user out and is asked to be changed.
    let r = admin
        .post(&format!("/api/v1/users/{bob_id}/password"), json!({}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let made = r.body["generated_password"].as_str().unwrap().to_owned();
    let bob = t.client();
    let r = bob.sign_in("bob", &made).await;
    assert_eq!(r.body["restriction"], "password_change_required");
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
    assert_eq!(admin.get("/api/v1/users/not-a-number").await.status, 404);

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
        (e["actor_name"].as_str(), e["ip"].as_str()),
        (Some("ada"), Some("127.0.0.1"))
    );
    // Paging.
    let p1 = root.get("/api/v1/audit?limit=2").await;
    let before = p1.body["next_before"].as_i64().unwrap();
    let p2 = root
        .get(&format!("/api/v1/audit?limit=2&before={before}"))
        .await;
    assert!(p2.body["items"][0]["id"].as_i64().unwrap() < before);
}

#[tokio::test]
async fn nobody_else_can_take_over_the_super_administrator() {
    let t = TestServer::start().await;
    let root = t.setup().await;
    let root_id = root.get("/api/v1/me").await.body["user"]["id"]
        .as_i64()
        .unwrap();
    let (admin, _) = t.user(&root, "ada", "admin").await;
    let (ann, _) = t.user(&root, "ann", "user").await;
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
            (403, "super_admin_protected"),
            "{}",
            r.text
        );
    }
    assert_eq!(root.get("/api/v1/me").await.status, 200);
    // Not even the super administrator demotes or disables themself: the
    // role moves by transfer.
    let r = root
        .patch(
            &format!("/api/v1/users/{root_id}"),
            json!({"role": "admin"}),
        )
        .await;
    assert_eq!(r.code(), "super_admin_protected");
    // Only the holder transfers.
    let ann_id = ann.get("/api/v1/me").await.body["user"]["id"]
        .as_i64()
        .unwrap();
    let r = admin
        .post(
            "/api/v1/super-admin/transfer",
            json!({"user_id": ann_id, "password": PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 403);
    let r = root
        .post(
            "/api/v1/super-admin/transfer",
            json!({"user_id": ann_id, "password": "wrong one entirely"}),
        )
        .await;
    assert_eq!(r.code(), "wrong_password");
    let r = root
        .post(
            "/api/v1/super-admin/transfer",
            json!({"user_id": 9999, "password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 404);
    let r = root
        .post(
            "/api/v1/super-admin/transfer",
            json!({"user_id": ann_id, "password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["user"]["role"], "admin");
    let me = ann.get("/api/v1/me").await;
    assert_eq!(me.body["user"]["role"], "super_admin");
    assert_eq!(ann.get("/api/v1/super-admin").await.body["username"], "ann");
    // The former holder is an ordinary administrator now.
    let r = root
        .post(
            "/api/v1/super-admin/transfer",
            json!({"user_id": root_id, "password": ROOT_PASSWORD}),
        )
        .await;
    assert_eq!(r.status, 403);
    let r = root
        .post(
            &format!("/api/v1/users/{ann_id}/password"),
            json!({"password": PASSWORD}),
        )
        .await;
    assert_eq!(r.code(), "super_admin_protected");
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
    let r = ann
        .post("/api/v1/me/totp", json!({"password": PASSWORD}))
        .await;
    let secret = icv_server::totp::decode_secret(r.body["secret"].as_str().unwrap()).unwrap();
    let step = icv_server::totp::step_at(icv_catalog::time::now_ms());
    let r = ann
        .post(
            "/api/v1/me/totp/confirm",
            json!({"code": format!("{:06}", icv_server::totp::code_at(&secret, step))}),
        )
        .await;
    assert_eq!(r.status, 200);
    let c = t.client();
    let r = c.sign_in("ann", PASSWORD).await;
    assert_eq!(r.body["state"], "mfa_required");
    let r = root.delete(&format!("/api/v1/users/{ann_id}/totp")).await;
    assert_eq!(r.status, 204);
    let d = t.client();
    assert_eq!(d.sign_in("ann", PASSWORD).await.body["state"], "signed_in");
}
