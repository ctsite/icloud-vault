//! Shapes shared by several routes. Times are RFC 3339 strings in UTC;
//! ids are integers.

use icv_catalog::{Role, SuperAdministrator, User};
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;

use crate::util::{rfc3339, rfc3339_opt};

/// A user's role on the website.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoleView {
    /// The one administrator who also sees every account's photos.
    SuperAdmin,
    Admin,
    User,
}

impl From<Role> for RoleView {
    fn from(r: Role) -> Self {
        match r {
            Role::SuperAdmin => Self::SuperAdmin,
            Role::Admin => Self::Admin,
            Role::User => Self::User,
        }
    }
}

/// A user, as administrators and the user see it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct UserView {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub role: RoleView,
    /// `zh-TW`, `en`, or null to follow the browser.
    pub locale: Option<String>,
    /// The user has to choose a new password before anything else.
    pub must_change_password: bool,
    pub disabled: bool,
    pub totp_enabled: bool,
    pub last_login_at: Option<String>,
    pub created_at: String,
}

impl From<&User> for UserView {
    fn from(u: &User) -> Self {
        Self {
            id: u.id.get(),
            username: u.username.clone(),
            display_name: u.display_name.clone(),
            role: u.role.into(),
            locale: u.locale.clone(),
            must_change_password: u.must_change_password,
            disabled: u.disabled,
            totp_enabled: u.totp_enabled,
            last_login_at: rfc3339_opt(u.last_login_at),
            created_at: rfc3339(u.created_at),
        }
    }
}

/// Who the super administrator is. Everyone signed in may know: this user
/// sees every account's photos.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SuperAdminView {
    pub id: i64,
    pub username: String,
    pub display_name: String,
}

impl From<SuperAdministrator> for SuperAdminView {
    fn from(s: SuperAdministrator) -> Self {
        Self {
            id: s.id.get(),
            username: s.username,
            display_name: s.display_name,
        }
    }
}

/// A count of things changed.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Count {
    pub count: u64,
}

/// A password confirmation.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordConfirmation {
    pub password: String,
}

/// The languages of the website.
pub const LOCALES: &[&str] = &["zh-TW", "en"];

/// Errors unless `locale` is one of [`LOCALES`].
pub fn check_locale(field: &str, locale: Option<&str>) -> Result<(), crate::error::ApiError> {
    match locale {
        None => Ok(()),
        Some(l) if LOCALES.contains(&l) => Ok(()),
        Some(_) => Err(crate::error::ApiError::invalid(
            field,
            "unknown_locale",
            "the language is zh-TW or en",
        )),
    }
}

/// Distinguishes a missing field (`None`) from `null` (`Some(None)`).
pub fn double_option<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// Errors unless a username can be used: 1 to 64 characters, no spaces or
/// control characters.
pub fn check_username(name: &str) -> Result<(), crate::error::ApiError> {
    let n = name.chars().count();
    if n == 0 || n > 64 {
        return Err(crate::error::ApiError::invalid(
            "username",
            "length",
            "a username has 1 to 64 characters",
        ));
    }
    if name.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(crate::error::ApiError::invalid(
            "username",
            "characters",
            "a username has no spaces or control characters",
        ));
    }
    Ok(())
}

/// Errors unless a display name can be used: 1 to 100 characters.
pub fn check_display_name(name: &str) -> Result<(), crate::error::ApiError> {
    let n = name.trim().chars().count();
    if n == 0 || n > 100 || name.chars().any(char::is_control) {
        return Err(crate::error::ApiError::invalid(
            "display_name",
            "length",
            "a display name has 1 to 100 characters",
        ));
    }
    Ok(())
}
