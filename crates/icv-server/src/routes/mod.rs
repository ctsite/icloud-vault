//! The `/api/v1` routes. One table ([`api`]) makes both the router and the
//! OpenAPI description, so they cannot disagree.

pub mod accounts;
pub mod activity;
pub mod albums;
pub mod backup_health;
pub mod channels;
pub mod downloads;
pub mod files;
pub mod folders;
pub mod free_space;
pub mod integrations;
pub mod library;
pub mod link;
pub mod me;
pub mod meta;
pub mod network;
pub mod passkeys;
pub mod people;
pub mod photos;
pub mod session;
pub mod settings;
pub mod setup;
pub mod shared_albums;
pub mod stream;
pub mod updates;
pub mod users;
pub mod vault;
pub mod views;

use std::collections::HashSet;
use std::sync::Arc;

use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::auth::{self, Auth};
use crate::state::AppState;

/// The extension of the operations that are not available while the super
/// administrator is signed in as someone else (value `unavailable`): the
/// person's sign-in security (and other users'), freeing iCloud space,
/// changing API tokens and webhooks, and what would send the person
/// something. They answer `403 auth.impersonating` then, before anything
/// else is looked at.
pub const WHILE_ACTING: &str = "x-while-impersonating";

/// Operations: (method, path as routed).
pub type Operations = HashSet<(http::Method, String)>;

/// The operations the API description marks with [`WHILE_ACTING`].
pub fn unavailable_while_acting(doc: &utoipa::openapi::OpenApi) -> Operations {
    let mut out = HashSet::new();
    for (path, item) in &doc.paths.paths {
        let ops = [
            (http::Method::GET, &item.get),
            (http::Method::PUT, &item.put),
            (http::Method::POST, &item.post),
            (http::Method::DELETE, &item.delete),
            (http::Method::PATCH, &item.patch),
        ];
        for (method, op) in ops {
            let marked = op
                .as_ref()
                .and_then(|o| o.extensions.as_ref())
                .is_some_and(|e| e.contains_key(WHILE_ACTING));
            if marked {
                out.insert((method, path.clone()));
            }
        }
    }
    out
}

/// The one guard of the operations marked [`WHILE_ACTING`].
pub(crate) async fn while_acting(
    State((state, unavailable)): State<(AppState, Arc<Operations>)>,
    req: Request,
    next: Next,
) -> Response {
    let marked = req
        .extensions()
        .get::<MatchedPath>()
        .is_some_and(|p| unavailable.contains(&(req.method().clone(), p.as_str().to_owned())));
    if !marked {
        return next.run(req).await;
    }
    let (mut parts, body) = req.into_parts();
    match auth::resolve(&mut parts, &state).await {
        Ok(Auth::User(s)) if s.acting.is_some() => {
            return auth::impersonating(&s.user.display_name).into_response();
        }
        Err(e) => return e.into_response(),
        Ok(_) => {}
    }
    next.run(Request::from_parts(parts, body)).await
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Vault for iCloud",
        description = "The HTTP API of Vault for iCloud. Keys are camelCase, ids are \
            strings, times are RFC 3339 in UTC. Errors are problem documents \
            (application/problem+json) with a stable `code`, an English message key \
            (`message`, with `{placeholders}`) and its `args`; the website translates \
            the key. Web sessions use a cookie (`icv_session`, or `__Host-icv_session` \
            over HTTPS); requests that change something send `X-CSRF-Token` (the \
            `csrfToken` of `GET /session`, which also works before signing in). Third \
            parties use API tokens: `Authorization: Bearer icv_...`.",
        license(name = "MIT OR Apache-2.0"),
    ),
    modifiers(&Security),
    components(schemas(crate::error::Problem, crate::error::FieldError, crate::messages::Message)),
    tags(
        (name = "session", description = "Signing in and out"),
        (name = "setup", description = "First-run setup"),
        (name = "me", description = "The signed-in user's own settings"),
        (name = "users", description = "Users and roles"),
        (name = "settings", description = "Instance and network settings"),
        (name = "audit", description = "The audit log"),
        (name = "notifications", description = "The notification centre"),
        (name = "events", description = "Live events"),
        (name = "accounts", description = "iCloud accounts, their syncs and the vault"),
        (name = "link", description = "Linking an Apple ID and signing in to Apple again"),
        (name = "meta", description = "Health, this description, the caller"),
        (name = "updates", description = "The version, new releases and upgrading"),
        (name = "library", description = "The album site: lists, albums, search, items, files, downloads, the vault's trash"),
        (name = "integrations", description = "API tokens, webhooks, events and annotations for analysis services"),
        (name = "files", description = "The backup of iCloud Drive: folders, items, contents, archives, the files' trash, search, settings"),
    )
)]
pub struct ApiDoc;

struct Security;

impl Modify for Security {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let c = openapi.components.get_or_insert_with(Default::default);
        c.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::with_description(
                crate::auth::SESSION_COOKIE,
                "The session cookie (`__Host-icv_session` over HTTPS)",
            ))),
        );
        c.add_security_scheme(
            "csrf",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::with_description(
                "X-CSRF-Token",
                "The session's `csrf_token`, on requests that change something",
            ))),
        );
        c.add_security_scheme(
            "bearer",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .description(Some("An API token, `icv_...`"))
                    .build(),
            ),
        );
    }
}

/// Every route of the API.
pub fn api() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi())
        .routes(routes!(
            session::get_session,
            session::sign_in,
            session::sign_out
        ))
        .routes(routes!(session::complete_totp))
        .routes(routes!(session::elevate_session))
        .routes(routes!(session::stop_impersonating))
        .routes(routes!(passkeys::passkey_sign_in_options))
        .routes(routes!(passkeys::passkey_sign_in))
        .routes(routes!(passkeys::passkey_confirm_options))
        .routes(routes!(passkeys::list_my_passkeys, passkeys::add_passkey))
        .routes(routes!(passkeys::passkey_registration_options))
        .routes(routes!(passkeys::rename_passkey, passkeys::remove_passkey))
        .routes(routes!(
            passkeys::list_user_passkeys,
            passkeys::remove_user_passkeys
        ))
        .routes(routes!(passkeys::passkey_summary))
        .routes(routes!(setup::get_setup))
        .routes(routes!(setup::verify_setup_code))
        .routes(routes!(setup::create_first_admin))
        .routes(routes!(me::get_me, me::update_me))
        .routes(routes!(me::update_preferences))
        .routes(routes!(me::change_password))
        .routes(routes!(me::list_sessions, me::revoke_other_sessions))
        .routes(routes!(me::revoke_session))
        .routes(routes!(me::start_totp))
        .routes(routes!(me::enable_totp))
        .routes(routes!(me::disable_totp))
        .routes(routes!(me::regenerate_recovery_codes))
        .routes(routes!(users::list_users, users::create_user))
        .routes(routes!(
            users::get_user,
            users::update_user,
            users::delete_user
        ))
        .routes(routes!(users::reset_user_password))
        .routes(routes!(users::remove_user_totp))
        .routes(routes!(users::revoke_user_sessions))
        .routes(routes!(users::impersonate_user))
        .routes(routes!(users::get_super_admin))
        .routes(routes!(users::transfer_super_admin))
        .routes(routes!(settings::get_settings, settings::update_settings))
        .routes(routes!(settings::get_instance))
        .routes(routes!(network::get_network, network::apply_network))
        .routes(routes!(network::validate_certificate))
        .routes(routes!(network::list_certificate_files))
        .routes(routes!(network::get_package_network))
        .routes(routes!(network::change_ports))
        .routes(routes!(network::check_ports))
        .routes(routes!(network::get_port_change))
        .routes(routes!(activity::list_audit))
        .routes(routes!(activity::list_notifications))
        .routes(routes!(activity::mark_notification_read))
        .routes(routes!(activity::mark_all_notifications_read))
        .routes(routes!(activity::get_attention))
        .routes(routes!(stream::open_stream))
        .routes(routes!(meta::get_health))
        .routes(routes!(meta::get_openapi))
        .routes(routes!(meta::whoami))
        .routes(routes!(meta::password_strength))
        .routes(routes!(accounts::list_accounts, link::create_account))
        .routes(routes!(
            accounts::get_account,
            accounts::update_account,
            accounts::remove_account
        ))
        .routes(routes!(accounts::removal_preview))
        .routes(routes!(accounts::add_viewer, accounts::remove_viewer))
        .routes(routes!(accounts::start_sync))
        .routes(routes!(accounts::pause_sync))
        .routes(routes!(accounts::resume_sync))
        .routes(routes!(accounts::cancel_sync))
        .routes(routes!(accounts::list_runs))
        .routes(routes!(accounts::get_run))
        .routes(routes!(accounts::list_failures))
        .routes(routes!(accounts::retry_failures))
        .routes(routes!(accounts::confirm_held))
        .routes(routes!(accounts::keep_held))
        .routes(routes!(accounts::held_items))
        .routes(routes!(accounts::get_schedule))
        .routes(routes!(accounts::viewer_candidates))
        .routes(routes!(accounts::change_owner))
        .routes(routes!(folders::owner_preview))
        .routes(routes!(folders::retry_folder_move))
        .routes(routes!(folders::choose_folder))
        .routes(routes!(folders::dismiss_folder_move))
        .routes(routes!(folders::link_folder))
        .routes(routes!(free_space::free_space_limits))
        .routes(routes!(backup_health::unrecoverable_files))
        .routes(routes!(backup_health::recheck_unrecoverable))
        .routes(routes!(free_space::free_space_candidates))
        .routes(routes!(free_space::free_space_dry_run))
        .routes(routes!(free_space::start_free_space_run))
        .routes(routes!(free_space::list_free_space_runs))
        .routes(routes!(free_space::get_free_space_run))
        .routes(routes!(free_space::cancel_free_space_run))
        .routes(routes!(free_space::stop_free_space_run))
        .routes(routes!(free_space::dismiss_free_space_run))
        .routes(routes!(vault::storage))
        .routes(routes!(vault::activity))
        .routes(routes!(link::link_context))
        .routes(routes!(link::start_apple_session))
        .routes(routes!(link::get_apple_session, link::drop_apple_session))
        .routes(routes!(link::verify_code))
        .routes(routes!(link::another_code))
        .routes(routes!(link::sign_in_again))
        .routes(routes!(vault::vault_summary))
        .routes(routes!(
            vault::list_roots,
            vault::add_root,
            vault::remove_root
        ))
        .routes(routes!(settings::security_summary))
        .routes(routes!(vault::list_folders))
        .routes(routes!(vault::layout_preview))
        .routes(routes!(channels::list_channels, channels::create_channel))
        .routes(routes!(channels::update_channel, channels::delete_channel))
        .routes(routes!(channels::list_deliveries))
        .routes(routes!(channels::test_channel))
        .routes(routes!(channels::my_channels))
        .routes(routes!(channels::update_my_channel))
        .routes(routes!(channels::test_my_channel))
        .routes(routes!(updates::get_updates))
        .routes(routes!(updates::check_updates))
        .routes(routes!(updates::skip_version, updates::unskip_version))
        .routes(routes!(updates::remind_later))
        .routes(routes!(updates::start_upgrade, updates::get_upgrade))
        .routes(routes!(updates::get_upgrade_log))
        .routes(routes!(library::list_assets))
        .routes(routes!(library::list_buckets))
        .routes(routes!(library::library_counts))
        .routes(routes!(library::list_facets))
        .routes(routes!(library::remove_items))
        .routes(routes!(library::restore_items))
        .routes(routes!(library::purge_items))
        .routes(routes!(library::empty_trash))
        .routes(routes!(photos::get_asset))
        .routes(routes!(photos::get_thumb))
        .routes(routes!(photos::get_preview))
        .routes(routes!(photos::get_video))
        .routes(routes!(photos::get_live_video))
        .routes(routes!(photos::get_poster))
        .routes(routes!(photos::get_web))
        .routes(routes!(photos::get_file))
        .routes(routes!(photos::get_original))
        .routes(routes!(photos::get_archive))
        .routes(routes!(downloads::estimate_download))
        .routes(routes!(downloads::create_download))
        .routes(routes!(downloads::get_download))
        .routes(routes!(files::files_locations))
        .routes(routes!(files::files_folder))
        .routes(routes!(files::files_item))
        .routes(routes!(files::files_content))
        .routes(routes!(files::files_version))
        .routes(routes!(files::files_view))
        .routes(routes!(files::files_thumb))
        .routes(routes!(files::files_text))
        .routes(routes!(files::files_zip_estimate))
        .routes(routes!(files::files_zip_create))
        .routes(routes!(files::files_zip_get))
        .routes(routes!(files::files_remove_preview))
        .routes(routes!(files::files_remove))
        .routes(routes!(files::files_trash))
        .routes(routes!(files::files_trash_restore))
        .routes(routes!(files::files_trash_purge))
        .routes(routes!(files::files_trash_empty))
        .routes(routes!(files::files_left_icloud))
        .routes(routes!(files::files_search))
        .routes(routes!(
            files::get_files_settings,
            files::put_files_settings
        ))
        .routes(routes!(files::files_estimate))
        .routes(routes!(files::confirm_held_files))
        .routes(routes!(files::keep_held_files))
        .routes(routes!(albums::list_albums))
        .routes(routes!(albums::get_album))
        .routes(routes!(albums::search_suggestions))
        .routes(routes!(albums::search_options))
        .routes(routes!(shared_albums::list_shared_albums))
        .routes(routes!(shared_albums::get_shared_album))
        .routes(routes!(shared_albums::remove_shared_album))
        .routes(routes!(shared_albums::confirm_shared_held))
        .routes(routes!(shared_albums::keep_shared_held))
        .routes(routes!(people::list_people))
        .routes(routes!(people::get_person))
        .routes(routes!(people::get_avatar))
        .routes(routes!(
            integrations::list_tokens,
            integrations::create_token
        ))
        .routes(routes!(integrations::revoke_token))
        .routes(routes!(
            integrations::list_webhooks,
            integrations::create_webhook
        ))
        .routes(routes!(
            integrations::update_webhook,
            integrations::delete_webhook
        ))
        .routes(routes!(integrations::test_webhook))
        .routes(routes!(integrations::list_webhook_deliveries))
        .routes(routes!(integrations::resend_delivery))
        .routes(routes!(integrations::pull_events))
        .routes(routes!(
            integrations::get_annotation,
            integrations::put_annotation,
            integrations::delete_annotation
        ))
}

/// The OpenAPI description of the API.
pub fn openapi() -> utoipa::openapi::OpenApi {
    api().into_openapi()
}
