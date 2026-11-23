//! Instance settings (administrators) and what anyone may know about the
//! instance.

use axum::Json;
use axum::extract::State;
use icv_catalog::{Reader, SETTING_USERS_MAY_LINK};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::Admin;
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::ApiJson;
use crate::routes::views::check_language;
use crate::state::AppState;
use crate::util::now_ms;

const KEY_INSTANCE: &str = "instance";
const KEY_SECURITY: &str = "security";
/// The update-check settings.
pub const KEY_UPDATES: &str = "updates";

/// The name shown when none is set.
pub const DEFAULT_NAME: &str = "Vault for iCloud";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct StoredInstance {
    name: Option<String>,
    default_locale: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct StoredSecurity {
    require_totp: bool,
}

/// How the service looks for new versions (the check itself comes later).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdateCheckSettings {
    /// Look for new versions when administrators open the website.
    pub automatic: bool,
    /// Also offer preview releases.
    pub include_prereleases: bool,
}

impl Default for UpdateCheckSettings {
    fn default() -> Self {
        Self {
            automatic: true,
            include_prereleases: false,
        }
    }
}

/// Settings of the whole instance.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstanceSettings {
    /// The instance's name (title bar, authenticator apps).
    pub name: String,
    /// The language for people who chose none and whose browser asks for
    /// neither: `zh-TW`, `en`, or null to follow the browser.
    pub default_language: Option<String>,
    /// Users may link their own iCloud accounts.
    pub users_may_link_accounts: bool,
    /// Everyone must set up a second factor.
    pub require_totp: bool,
    pub update_check: UpdateCheckSettings,
}

/// Whether the instance requires a second factor.
pub fn require_totp(r: &Reader<'_>) -> icv_catalog::Result<bool> {
    Ok(r.setting::<StoredSecurity>(KEY_SECURITY)?
        .unwrap_or_default()
        .require_totp)
}

fn read(r: &Reader<'_>) -> icv_catalog::Result<InstanceSettings> {
    let inst = r
        .setting::<StoredInstance>(KEY_INSTANCE)?
        .unwrap_or_default();
    Ok(InstanceSettings {
        name: inst.name.unwrap_or_else(|| DEFAULT_NAME.to_owned()),
        default_language: inst.default_locale,
        users_may_link_accounts: r.setting::<bool>(SETTING_USERS_MAY_LINK)?.unwrap_or(true),
        require_totp: require_totp(r)?,
        update_check: r
            .setting::<UpdateCheckSettings>(KEY_UPDATES)?
            .unwrap_or_default(),
    })
}

/// The instance's name.
pub async fn instance_name(state: &AppState) -> ApiResult<String> {
    state.db(|c| Ok(read(&c.reader()?)?.name)).await
}

/// The instance settings.
#[utoipa::path(get, path = "/api/v1/settings", tag = "settings",
    responses((status = 200, body = InstanceSettings), (status = 401, body = Problem), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn get_settings(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<InstanceSettings>> {
    Ok(Json(state.db(|c| read(&c.reader()?)).await?))
}

/// Changes to the instance settings; missing fields stay.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InstanceSettingsUpdate {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "crate::routes::views::double_option")]
    #[schema(value_type = Option<String>)]
    pub default_language: Option<Option<String>>,
    pub users_may_link_accounts: Option<bool>,
    pub require_totp: Option<bool>,
    pub update_check: Option<UpdateCheckSettings>,
}

/// Changes instance settings. Each change is in the audit log.
#[utoipa::path(patch, path = "/api/v1/settings", tag = "settings", request_body = InstanceSettingsUpdate,
    responses((status = 200, body = InstanceSettings), (status = 422, body = Problem)),
    security(("session" = []), ("csrf" = [])))]
pub async fn update_settings(
    State(state): State<AppState>,
    Admin(admin): Admin,
    ApiJson(req): ApiJson<InstanceSettingsUpdate>,
) -> ApiResult<Json<InstanceSettings>> {
    if let Some(n) = &req.name {
        let len = n.trim().chars().count();
        if len == 0 || len > 100 || n.chars().any(char::is_control) {
            return Err(ApiError::validation("name", "name.invalid"));
        }
    }
    if let Some(l) = &req.default_language {
        check_language("defaultLanguage", l.as_deref())?;
    }
    let actor = admin.actor();
    let now = now_ms();
    let out = state
        .db(move |c| {
            let current = {
                let r = c.reader()?;
                (
                    r.setting::<StoredInstance>(KEY_INSTANCE)?
                        .unwrap_or_default(),
                    r.setting::<StoredSecurity>(KEY_SECURITY)?
                        .unwrap_or_default(),
                )
            };
            let mut w = c.writer()?;
            if req.name.is_some() || req.default_language.is_some() {
                let mut inst = current.0;
                if let Some(n) = req.name {
                    inst.name = Some(n.trim().to_owned());
                }
                if let Some(l) = req.default_language {
                    inst.default_locale = l;
                }
                w.set_setting(&actor, KEY_INSTANCE, &inst, now)?;
            }
            if let Some(v) = req.users_may_link_accounts {
                w.set_setting(&actor, SETTING_USERS_MAY_LINK, &v, now)?;
            }
            if let Some(v) = req.require_totp {
                let mut sec = current.1;
                sec.require_totp = v;
                w.set_setting(&actor, KEY_SECURITY, &sec, now)?;
            }
            if let Some(u) = req.update_check {
                w.set_setting(&actor, KEY_UPDATES, &u, now)?;
            }
            drop(w);
            read(&c.reader()?)
        })
        .await?;
    Ok(Json(out))
}

/// What anyone may know about the instance (for the sign-in page).
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstanceInfo {
    pub name: String,
    pub default_language: Option<String>,
    /// The service's version.
    pub version: String,
    /// No administrator exists yet.
    pub setup_required: bool,
}

/// The instance's name, default language and version.
#[utoipa::path(get, path = "/api/v1/instance", tag = "settings",
    responses((status = 200, body = InstanceInfo)), security(()))]
pub async fn get_instance(State(state): State<AppState>) -> ApiResult<Json<InstanceInfo>> {
    let s = state.db(|c| read(&c.reader()?)).await?;
    Ok(Json(InstanceInfo {
        name: s.name,
        default_language: s.default_language,
        version: state.options().version.clone(),
        setup_required: state.inner.setup.current().is_some(),
    }))
}

/// Who would be affected by requiring two-step verification.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SecuritySummary {
    pub user_count: usize,
    /// Enabled users without two-step verification.
    pub without_totp: Vec<crate::routes::views::UserSummary>,
}

/// How many users there are and which enabled ones have no two-step
/// verification (administrators).
#[utoipa::path(get, path = "/api/v1/settings/security", tag = "settings",
    responses((status = 200, body = SecuritySummary), (status = 403, body = Problem)),
    security(("session" = [])))]
pub async fn security_summary(
    State(state): State<AppState>,
    _admin: Admin,
) -> ApiResult<Json<SecuritySummary>> {
    let users = state.db(|c| c.reader()?.users()).await?;
    Ok(Json(SecuritySummary {
        user_count: users.len(),
        without_totp: users
            .iter()
            .filter(|u| !u.disabled && !u.totp_enabled)
            .map(crate::routes::views::UserSummary::from)
            .collect(),
    }))
}
