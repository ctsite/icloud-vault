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
