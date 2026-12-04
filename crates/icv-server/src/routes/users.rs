//! Users and roles, for administrators; who the super administrator is,
//! for everyone; handing that role on.
//!
//! The super administrator may sign in as anyone (and so see their photos),
//! so nobody else may do to that user what would let them take it over:
//! reset the password,
//! remove the second factor, sign it out, change its role, disable or
//! delete it (`user.super_admin_protected`). The role moves only by a
//! transfer from its holder (or `icloud-vault super-admin transfer` on the
//! host). Administrators cannot demote, disable or delete themselves
//! (`user.cannot_change_self`).

use axum::Json;
use axum::extract::State;
use axum::response::Response;
use http::StatusCode;
use icv_catalog::{AccessRole, AuditEntry, NewUser, Role, User, UserId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::auth::{Admin, AnyUser, SessionAuth, SuperAdmin};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::{ApiJson, ApiPath, OptionalJson, parse_id};
use crate::passkeys::Confirmation;
use crate::routes::session::{SessionView, answer_with_session, audit, resolve_new, rotate, view};
use crate::routes::views::{
    Count, RoleView, SuperAdminView, UserView, check_language, display_name, username,
};
use crate::state::AppState;
use crate::util::rfc3339;

/// A user in the administrators' list.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserListItem {
    #[serde(flatten)]
    pub user: UserView,
    /// iCloud accounts the user owns.
    pub owned_accounts: u32,
    /// iCloud accounts the user may view (owned not counted).
    pub viewable_accounts: u32,
}

/// The users.
#[derive(Debug, Serialize, ToSchema)]
pub struct UserList {
    pub items: Vec<UserListItem>,
}

/// One user's access to one iCloud account.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GrantView {
    pub account_id: String,
    /// `owner` or `viewer`.
    pub role: String,
    pub granted_by: Option<String>,
    pub granted_at: String,
}

/// A user with their access.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserDetail {
    #[serde(flatten)]
    pub user: UserView,
    pub grants: Vec<GrantView>,
    /// Signed-in sessions.
    pub sessions: u32,
}

/// The users, by name.
#[utoipa::path(get, path = "/api/v1/users", tag = "users",
    responses((status = 200, body = UserList), (status = 401, body = Problem), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn list_users(State(state): State<AppState>, _admin: Admin) -> ApiResult<Json<UserList>> {
    let rows = state
        .db(|c| {
            let r = c.reader()?;
            let users = r.users()?;
            let mut out = Vec::with_capacity(users.len());
            for u in users {
                let grants = r.user_grants(u.id)?;
                out.push((u, grants));
            }
            Ok(out)
        })
        .await?;
    Ok(Json(UserList {
        items: rows
            .into_iter()
            .map(|(u, g)| UserListItem {
                user: (&u).into(),
                owned_accounts: count(&g, AccessRole::Owner),
                viewable_accounts: count(&g, AccessRole::Viewer),
            })
            .collect(),
    }))
}

fn count(grants: &[icv_catalog::Grant], role: AccessRole) -> u32 {
    u32::try_from(grants.iter().filter(|g| g.role == role).count()).unwrap_or(u32::MAX)
}

/// A new user.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewUserRequest {
    /// 2 to 32 characters of `a-z 0-9 . _ -`; stored in lower case.
    pub username: String,
    pub display_name: String,
    /// `admin` or `user` (the super administrator is made at setup).
    pub role: RoleView,
    /// The first password; leave it out to have one made (and shown once).
    pub password: Option<String>,
    /// Ask for a new password at the first sign-in (default: yes).
    #[serde(default = "yes")]
    pub must_change_password: bool,
    /// `zh-TW` or `en`; leave out to follow the browser.
    #[serde(default)]
    pub language: Option<String>,
}

fn yes() -> bool {
    true
}

/// A user just made.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedUser {
    pub user: UserView,
    /// The password that was made, when none was given. Shown only now.
    pub generated_password: Option<String>,
}

fn to_role(r: RoleView) -> ApiResult<Role> {
    match r {
        RoleView::Admin => Ok(Role::Admin),
        RoleView::User => Ok(Role::User),
        RoleView::SuperAdmin => Err(ApiError::validation("role", "role.invalid")),
    }
}

/// Creates a user.
#[utoipa::path(post, path = "/api/v1/users", tag = "users", request_body = NewUserRequest,
    responses(
        (status = 201, body = CreatedUser),
        (status = 422, body = Problem, description = "`validation.failed`: `username.invalid`, `username.taken`, `display_name.required`, `password.required`, `password.too_long`, `role.invalid`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn create_user(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiJson(req): ApiJson<NewUserRequest>,
) -> ApiResult<(StatusCode, Json<CreatedUser>)> {
    let mut problem = ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "validation.failed");
    let name = username(&req.username);
    let display = display_name(&req.display_name);
    if name.is_none() {
        problem = problem.field("username", "username.invalid");
    }
    if display.is_none() {
        problem = problem.field("displayName", "display_name.required");
    }
    if let Some(p) = &req.password
        && let Err(e) = crate::password::check_new("password", p)
    {
        problem.fields.extend(e.fields);
    }
    if let Err(e) = check_language("language", req.language.as_deref()) {
        problem.fields.extend(e.fields);
    }
    let role = match to_role(req.role) {
        Ok(r) => Some(r),
        Err(e) => {
            problem.fields.extend(e.fields);
            None
        }
    };
    let (Some(name), Some(display), Some(role)) = (name, display, role) else {
        return Err(problem);
    };
    if !problem.fields.is_empty() {
        return Err(problem);
    }
    let (password, generated) = match req.password {
        Some(p) => (Zeroizing::new(p), None),
        None => {
            let p = crate::password::generate();
            (Zeroizing::new(p.clone()), Some(p))
        }
    };
    let hash = state.passwords().hash(password).await?;
    let actor = admin.actor();
    let (language, must) = (
        req.language,
        req.must_change_password || generated.is_some(),
    );
    let now = state.now_ms();
    let user = state
        .db(move |c| {
            let id = c.writer()?.create_user(
                &actor,
                &NewUser {
                    username: &name,
                    display_name: &display,
                    password_hash: Some(&hash),
                    role,
                    locale: language.as_deref(),
                    must_change_password: must,
                },
                now,
            )?;
            c.reader()?.user(id)
        })
        .await
        .map_err(|e| {
            if e.code == "conflict" {
                ApiError::validation("username", "username.taken")
            } else {
                e
            }
        })?
        .ok_or_else(ApiError::not_found)?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedUser {
            user: (&user).into(),
            generated_password: generated,
        }),
    ))
}

async fn load(state: &AppState, id: &str) -> ApiResult<(User, Option<UserId>)> {
    let uid = UserId::new(parse_id("id", id).map_err(|_| ApiError::not_found())?);
    let (user, sa) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.user(uid)?, r.super_admin()?.map(|s| s.id)))
        })
        .await?;
    Ok((user.ok_or_else(ApiError::not_found)?, sa))
}

fn protected() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "user.super_admin_protected")
}

fn protect_super_admin(
    admin: &SessionAuth,
    target: &User,
    super_admin: Option<UserId>,
) -> ApiResult<()> {
    if super_admin == Some(target.id) && admin.user.id != target.id {
        return Err(protected());
    }
    Ok(())
}

fn not_self(admin: &SessionAuth, target: &User) -> ApiResult<()> {
    if admin.user.id == target.id {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "user.cannot_change_self",
        ));
    }
    Ok(())
}

/// A user and their access to iCloud accounts.
#[utoipa::path(get, path = "/api/v1/users/{id}", tag = "users", params(("id" = String, Path)),
    responses((status = 200, body = UserDetail), (status = 404, body = Problem)),
    security(("session" = [])))]
pub async fn get_user(
    State(state): State<AppState>,
    _admin: Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<UserDetail>> {
    let (user, _) = load(&state, &id).await?;
    let uid = user.id;
    let (grants, sessions) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.user_grants(uid)?, r.sessions(uid)?))
        })
        .await?;
    let now = state.now_ms();
    Ok(Json(UserDetail {
        user: (&user).into(),
        grants: grants
            .into_iter()
            .map(|g| GrantView {
                account_id: g.account.to_string(),
                role: g.role.as_str().to_owned(),
                granted_by: g.granted_by.map(|u| u.to_string()),
                granted_at: rfc3339(g.granted_at),
            })
            .collect(),
        sessions: u32::try_from(
            sessions
                .iter()
                .filter(|s| !s.mfa_pending && s.expires_at > now)
                .count(),
        )
        .unwrap_or(u32::MAX),
    }))
}

/// Changes to a user; missing fields stay.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UserUpdate {
    pub display_name: Option<String>,
    /// `admin` or `user`.
    pub role: Option<RoleView>,
    /// A disabled user cannot sign in and is signed out.
    pub disabled: Option<bool>,
}

/// Changes a user's display name, role, or whether they are disabled.
#[utoipa::path(patch, path = "/api/v1/users/{id}", tag = "users", params(("id" = String, Path)),
    request_body = UserUpdate,
    responses(
        (status = 200, body = UserView),
        (status = 403, body = Problem, description = "`user.super_admin_protected`"),
        (status = 409, body = Problem, description = "`user.cannot_change_self`, `user.last_admin`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn update_user(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<UserUpdate>,
) -> ApiResult<Json<UserView>> {
    let (target, sa) = load(&state, &id).await?;
    let role = req.role.map(to_role).transpose()?;
    if role.is_some() || req.disabled.is_some() {
        protect_super_admin(&admin, &target, sa)?;
        if sa == Some(target.id) {
            // The super administrator themself: the role moves by transfer.
            return Err(protected().detail("transfer the super administrator role first"));
        }
        if role.is_some_and(|r| r != target.role) || req.disabled == Some(true) {
            not_self(&admin, &target)?;
        }
    }
    let name = match &req.display_name {
        Some(n) => Some(
            display_name(n)
                .ok_or_else(|| ApiError::validation("displayName", "display_name.required"))?,
        ),
        None => None,
    };
    let actor = admin.actor();
    let uid = target.id;
    let disabled = req.disabled;
    let now = state.now_ms();
    let updated = state
        .db(move |c| {
            let mut w = c.writer()?;
            if let Some(name) = &name {
                w.update_profile(uid, Some(name), None, None, now)?;
                w.record_audit(
                    &actor,
                    &AuditEntry::new("user.update")
                        .target("user", uid.get())
                        .detail(json!({ "display_name": name })),
                    now,
                )?;
            }
            if let Some(role) = role {
                w.set_role(&actor, uid, role, now)?;
            }
            if let Some(d) = disabled {
                w.set_user_disabled(&actor, uid, d, now)?;
            }
            drop(w);
            c.reader()?.user(uid)
        })
        .await
        .map_err(last_admin)?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json((&updated).into()))
}

fn last_admin(e: ApiError) -> ApiError {
    if e.code == "conflict"
        && e.detail
            .as_deref()
            .is_some_and(|d| d.contains("last administrator"))
    {
        ApiError::new(StatusCode::CONFLICT, "user.last_admin")
    } else {
        e
    }
}

/// Deletes a user (their iCloud accounts and photos stay).
#[utoipa::path(delete, path = "/api/v1/users/{id}", tag = "users", params(("id" = String, Path)),
    responses(
        (status = 204),
        (status = 403, body = Problem, description = "`user.super_admin_protected`"),
        (status = 409, body = Problem, description = "`user.cannot_change_self`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn delete_user(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let (target, sa) = load(&state, &id).await?;
    if sa == Some(target.id) {
        return Err(protected());
    }
    not_self(&admin, &target)?;
    // Their accounts would be left without an owner.
    let uid = target.id;
    let owned = state
        .db(move |c| {
            Ok(c.reader()?
                .accounts()?
                .iter()
                .filter(|a| a.owner == Some(uid))
                .count())
        })
        .await?;
    if owned > 0 {
        let key = if owned == 1 {
            crate::messages::USER_OWNS_ACCOUNT
        } else {
            crate::messages::USER_OWNS_ACCOUNTS
        };
        return Err(ApiError::new(StatusCode::CONFLICT, "user.owns_accounts")
            .with_message(crate::messages::Message::new(key).arg("count", owned)));
    }
    let actor = admin.actor();
    let now = state.now_ms();
    state
        .db(move |c| c.writer()?.delete_user(&actor, target.id, now))
        .await
        .map_err(last_admin)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A password set by an administrator.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PasswordReset {
    /// Leave out to have one made (and shown once).
    pub password: Option<String>,
    /// Ask for a new password at the next sign-in (default: yes).
    #[serde(default = "yes")]
    pub must_change_password: bool,
}

/// The outcome of a password reset.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasswordResetResult {
    /// The password that was made, when none was given. Shown only now.
    pub generated_password: Option<String>,
    /// The passkeys that still sign in as the user: a new password does
    /// not remove them (`DELETE /users/{id}/passkeys` does, or the user in
    /// Settings and administration › Sign-in and security). The user is
    /// notified when there are any.
    pub passkeys: usize,
}

/// Sets a user's password and signs them out everywhere. Not for the
/// super administrator (unless it is the caller).
#[utoipa::path(post, path = "/api/v1/users/{id}/password", tag = "users", params(("id" = String, Path)),
    request_body = PasswordReset,
    responses(
        (status = 200, body = PasswordResetResult),
        (status = 403, body = Problem, description = "`user.super_admin_protected`"),
        (status = 422, body = Problem, description = "`password.required`, `password.too_long`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn reset_user_password(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiPath(id): ApiPath<String>,
    ApiJson(req): ApiJson<PasswordReset>,
) -> ApiResult<Json<PasswordResetResult>> {
    let (target, sa) = load(&state, &id).await?;
    protect_super_admin(&admin, &target, sa)?;
    let (password, generated) = match req.password {
        Some(p) => {
            crate::password::check_new("password", &p)?;
            (Zeroizing::new(p), None)
        }
        None => {
            let p = crate::password::generate();
            (Zeroizing::new(p.clone()), Some(p))
        }
    };
    let hash = state.passwords().hash(password).await?;
    let actor = admin.actor();
    let keep = (admin.user.id == target.id).then_some(admin.session.id);
    let must = req.must_change_password;
    let now = state.now_ms();
    let passkeys = state
        .db(move |c| {
            {
                let mut w = c.writer()?;
                w.set_password_hash(&actor, target.id, &hash, must, now)?;
                w.delete_user_sessions(target.id, keep)?;
            }
            crate::notify::after_password_change(c, &target, true, now)
        })
        .await?;
    Ok(Json(PasswordResetResult {
        generated_password: generated,
        passkeys,
    }))
}

/// Turns off a user's second factor (when they lost it). Not for the super
/// administrator.
#[utoipa::path(delete, path = "/api/v1/users/{id}/totp", tag = "users", params(("id" = String, Path)),
    responses((status = 204), (status = 403, body = Problem, description = "`user.super_admin_protected`")),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn remove_user_totp(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let (target, sa) = load(&state, &id).await?;
    protect_super_admin(&admin, &target, sa)?;
    let actor = admin.actor();
    let now = state.now_ms();
    state
        .db(move |c| c.writer()?.remove_totp(&actor, target.id, now))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Signs a user out everywhere. Not for the super administrator.
#[utoipa::path(delete, path = "/api/v1/users/{id}/sessions", tag = "users", params(("id" = String, Path)),
    responses((status = 200, body = Count), (status = 403, body = Problem, description = "`user.super_admin_protected`")),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn revoke_user_sessions(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<Count>> {
    let (target, sa) = load(&state, &id).await?;
    protect_super_admin(&admin, &target, sa)?;
    let keep = (admin.user.id == target.id).then_some(admin.session.id);
    let n = state
        .db(move |c| c.writer()?.delete_user_sessions(target.id, keep))
        .await?;
    audit(
        &state,
        admin.actor(),
        AuditEntry::new("auth.sessions_revoke").target("user", target.id.get()),
    )
    .await;
    Ok(Json(Count { count: n as u64 }))
}

/// Signs in as another user (the super administrator only): this browser's
/// session becomes theirs, with their role and what they see, until going
/// back (`DELETE /session/impersonation`) or after an hour without
/// activity. The cookie does not change. The user is not told; the audit
/// log is, and names the super administrator in all that is done meanwhile.
/// Not while already signed in as someone (go back first). Needs the super
/// administrator to have confirmed it's them within the last 15 minutes (a
/// sign-in, `POST /session/elevate`, or an earlier start with a
/// confirmation), or the password or a passkey in the body; otherwise
/// `auth.reauth_required`.
#[utoipa::path(post, path = "/api/v1/users/{id}/impersonate", tag = "users", params(("id" = String, Path)),
    request_body(content = Option<Confirmation>, description = "Optional: the super administrator's password or a passkey, when they have not confirmed it's them within the last 15 minutes"),
    responses(
        (status = 200, body = SessionView, description = "The session is now the user's (`impersonator` is set)"),
        (status = 401, body = Problem, description = "`auth.unauthenticated`, `passkey.not_registered`, `passkey.invalid`"),
        (status = 403, body = Problem, description = "`forbidden` (not the super administrator), `auth.token_not_accepted`, `auth.impersonating` (signed in as someone already), `auth.reauth_required` (no recent confirmation)"),
        (status = 404, body = Problem),
        (status = 409, body = Problem, description = "`user.impersonate_self`, `user.impersonate_disabled`, `passkey.challenge_expired`"),
        (status = 422, body = Problem, description = "`fields.password.code = auth.password_incorrect`"),
        (status = 429, body = Problem, description = "`auth.locked`"),
    ),
    extensions(("x-while-impersonating" = json!("unavailable"))),
    security(("session" = []), ("csrf" = [])))]
pub async fn impersonate_user(
    State(state): State<AppState>,
    SuperAdmin(s): SuperAdmin,
    ApiPath(id): ApiPath<String>,
    OptionalJson(req): OptionalJson<Confirmation>,
) -> ApiResult<Json<SessionView>> {
    let (target, _) = load(&state, &id).await?;
    if target.id == s.user.id {
        return Err(ApiError::new(StatusCode::CONFLICT, "user.impersonate_self"));
    }
    if target.disabled {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "user.impersonate_disabled",
        ));
    }
    if s.acting.is_some() {
        return Err(crate::auth::impersonating(&s.user.display_name));
    }
    confirm_start(&state, &s, req).await?;
    let (actor, session, now) = (s.real_actor(), s.session.id, state.now_ms());
    state
        .db(move |c| c.writer()?.start_acting(&actor, session, target.id, now))
        .await?;
    // Passkey challenges were for who the session was.
    state.inner.challenges.forget_session(session);
    let again = resolve_new(&state, &s.meta, &s.token).await?;
    let (v, _) = view(&state, &again).await?;
    Ok(Json(v))
}

/// What signing in as someone asks of the super administrator before it
/// begins: that they confirmed it's them within the window (15 minutes):
/// signed in, `POST /session/elevate`, or a confirmation given here before
/// (`Session.confirmedAt`). Or the password or a passkey now (`req`), which
/// is noted for the next start; a wrong password counts towards the lock.
/// It does not open the hidden area. Beginning and going back close the
/// hidden area but leave this window as it is.
async fn confirm_start(
    state: &AppState,
    s: &SessionAuth,
    req: Option<Confirmation>,
) -> ApiResult<()> {
    let Some(c) = req else {
        return if crate::routes::session::last_confirmation(state, s).is_some() {
            Ok(())
        } else {
            Err(ApiError::new(StatusCode::FORBIDDEN, "auth.reauth_required"))
        };
    };
    let how = crate::passkeys::confirm(state, s, "password", c).await?;
    if how == crate::passkeys::Confirmed::Password {
        audit(
            state,
            s.actor(),
            AuditEntry::new("auth.elevate").target("user", s.real().id.get()),
        )
        .await;
    }
    crate::routes::session::note_confirmed(state, s, how).await
}

/// Who the super administrator is; null before first-run setup.
#[utoipa::path(get, path = "/api/v1/super-admin", tag = "users",
    responses((status = 200, body = Option<SuperAdminView>), (status = 401, body = Problem)),
    security(("session" = [])))]
pub async fn get_super_admin(
    State(state): State<AppState>,
    _user: AnyUser,
) -> ApiResult<Json<Option<SuperAdminView>>> {
    let sa = state.db(|c| c.reader()?.super_admin()).await?;
    Ok(Json(sa.map(Into::into)))
}

/// Hands the role on.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TransferRequest {
    /// The new super administrator (an enabled user).
    pub user_id: String,
    /// The caller's password, or
    pub password: Option<String>,
    /// one of the caller's passkeys (an answer to `POST
    /// /session/elevate/options`).
    pub passkey: Option<crate::webauthn::AssertionResponse>,
}

/// Hands the super administrator role (and the view of every account's
/// photos) to another user; the caller becomes an administrator. Only the
/// current holder, with their password or a passkey.
#[utoipa::path(post, path = "/api/v1/super-admin/transfer", tag = "users", request_body = TransferRequest,
    responses(
        (status = 200, body = SessionView, description = "Transferred; the session cookie is renewed"),
        (status = 403, body = Problem, description = "`auth.forbidden` (not the super administrator)"),
        (status = 404, body = Problem, description = "No such enabled user"),
        (status = 401, body = Problem, description = "`passkey.not_registered`, `passkey.invalid`"),
        (status = 409, body = Problem, description = "`passkey.challenge_expired`"),
        (status = 422, body = Problem, description = "`fields.password.code = auth.password_incorrect`, `fields.userId.code = user.same`"),
    ), security(("session" = []), ("csrf" = [])))]
pub async fn transfer_super_admin(
    State(state): State<AppState>,
    SuperAdmin(s): SuperAdmin,
    ApiJson(req): ApiJson<TransferRequest>,
) -> ApiResult<Response> {
    let to = UserId::new(parse_id("userId", &req.user_id)?);
    if to == s.user.id {
        return Err(ApiError::validation("userId", "user.same"));
    }
    crate::passkeys::confirm(
        &state,
        &s,
        "password",
        crate::passkeys::Confirmation {
            password: req.password,
            passkey: req.passkey,
        },
    )
    .await?;
    let actor = s.actor();
    let now = state.now_ms();
    state
        .db(move |c| c.writer()?.transfer_super_admin(&actor, to, now))
        .await?;
    tracing::info!(
        to = to.get(),
        "the super administrator role was transferred"
    );
    let token = rotate(&state, &s, false, None).await?;
    answer_with_session(&state, &s.meta, &token, false, StatusCode::OK).await
}
