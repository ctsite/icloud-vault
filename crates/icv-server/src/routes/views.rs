//! Shapes shared by several routes. Keys are camelCase; ids are strings
//! (of digits); times are RFC 3339 strings in UTC; enumerations use the
//! catalog's words.

use icv_catalog::{PlaceLabel, Role, SuperAdministrator, User, UserId};
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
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

/// One of four avatar colours, fixed per user.
pub fn avatar_color(id: UserId) -> u8 {
    u8::try_from(id.get().rem_euclid(4)).unwrap_or(0)
}

/// A user as others see them.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserSummary {
    pub id: String,
    pub username: String,
    pub display_name: String,
    /// 0 to 3.
    pub avatar_color: u8,
}

impl From<&User> for UserSummary {
    fn from(u: &User) -> Self {
        Self {
            id: u.id.to_string(),
            username: u.username.clone(),
            display_name: u.display_name.clone(),
            avatar_color: avatar_color(u.id),
        }
    }
}

/// A user, as administrators see them.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserView {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub avatar_color: u8,
    pub role: RoleView,
    /// `zh-TW`, `en`, or null to follow the browser.
    pub language: Option<String>,
    /// The user has to choose a new password before anything else.
    pub must_change_password: bool,
    pub disabled: bool,
    pub totp_enabled: bool,
    pub last_login_at: Option<String>,
    /// When they last used the website: the later of the last sign-in and
    /// the last use of one of their browsers (counted at most once a
    /// minute). API tokens and the super administrator signed in as them
    /// do not count.
    pub last_active_at: Option<String>,
    pub created_at: String,
}

impl From<&User> for UserView {
    fn from(u: &User) -> Self {
        Self {
            id: u.id.to_string(),
            username: u.username.clone(),
            display_name: u.display_name.clone(),
            avatar_color: avatar_color(u.id),
            role: u.role.into(),
            language: u.locale.clone(),
            must_change_password: u.must_change_password,
            disabled: u.disabled,
            totp_enabled: u.totp_enabled,
            last_login_at: rfc3339_opt(u.last_login_at),
            last_active_at: rfc3339_opt(u.last_active_at),
            created_at: rfc3339(u.created_at),
        }
    }
}

/// Light, dark, or as the system.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// Which notifications a user wants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct NotificationPreferences {
    /// An iCloud account needs signing in again, or its syncs keep failing.
    pub account_problems: bool,
    /// Each finished sync.
    pub sync_reports: bool,
    /// System matters (administrators): certificates, disk space, updates.
    pub system: bool,
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            account_problems: true,
            sync_reports: false,
            system: true,
        }
    }
}

/// Theme and notification choices, kept with the user (the language is the
/// user's `locale`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StoredPreferences {
    pub theme: Theme,
    pub notifications: NotificationPreferences,
}

/// Personal settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    /// `zh-TW`, `en`, or null to follow the browser.
    pub language: Option<String>,
    pub theme: Theme,
    pub notifications: NotificationPreferences,
}

impl Preferences {
    pub fn of(u: &User) -> Self {
        let stored: StoredPreferences =
            serde_json::from_value(u.preferences.clone()).unwrap_or_default();
        Self {
            language: u.locale.clone(),
            theme: stored.theme,
            notifications: stored.notifications,
        }
    }
}

/// The second factor's state.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TotpStatus {
    pub enabled: bool,
    /// Unused recovery codes left; null while the second factor is off.
    pub recovery_codes_remaining: Option<i64>,
}

/// The signed-in user.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurrentUser {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub avatar_color: u8,
    pub role: RoleView,
    pub totp: TotpStatus,
    pub preferences: Preferences,
    pub must_change_password: bool,
}

/// The signed-in user's view of themself (reads the recovery codes left).
pub async fn current_user(state: &AppState, user: UserId) -> ApiResult<CurrentUser> {
    let (u, left) = state
        .db(move |c| {
            let r = c.reader()?;
            Ok((r.user(user)?, r.recovery_codes_remaining(user)?))
        })
        .await?;
    let u = u.ok_or_else(ApiError::unauthenticated)?;
    Ok(CurrentUser {
        id: u.id.to_string(),
        username: u.username.clone(),
        display_name: u.display_name.clone(),
        avatar_color: avatar_color(u.id),
        role: u.role.into(),
        totp: TotpStatus {
            enabled: u.totp_enabled,
            recovery_codes_remaining: u.totp_enabled.then_some(left),
        },
        preferences: Preferences::of(&u),
        must_change_password: u.must_change_password,
    })
}

/// Who the super administrator is. Everyone signed in may know: this user
/// sees every account's photos.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SuperAdminView {
    pub id: String,
    pub username: String,
    pub display_name: String,
}

impl From<SuperAdministrator> for SuperAdminView {
    fn from(s: SuperAdministrator) -> Self {
        Self {
            id: s.id.to_string(),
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

/// Errors unless `language` looks like a language tag (`en`, `zh-TW`):
/// the website decides which it has translations for; the server keeps
/// what it is given.
pub fn check_language(field: &str, language: Option<&str>) -> Result<(), ApiError> {
    let Some(l) = language else {
        return Ok(());
    };
    let ok = (2..=35).contains(&l.len())
        && l.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(ApiError::validation(field, "language.invalid"))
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

/// A username as stored: lower case, 2 to 32 characters of `a-z 0-9 . _
/// -`, starting with a letter or digit. `None` when it is not one.
pub fn username(input: &str) -> Option<String> {
    let name = input.trim().to_lowercase();
    let n = name.chars().count();
    let ok = (2..=32).contains(&n)
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    ok.then_some(name)
}

/// A display name as stored (trimmed), or `None` when empty or too long.
pub fn display_name(input: &str) -> Option<String> {
    let name = input.trim();
    let n = name.chars().count();
    ((1..=100).contains(&n) && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_and_display_names() {
        assert_eq!(username(" Ann.Lee ").as_deref(), Some("ann.lee"));
        assert_eq!(username("a1").as_deref(), Some("a1"));
        for bad in [
            "a",
            "-ann",
            ".ann",
            "ann lee",
            "ann@home",
            &"a".repeat(33),
            "",
            "änn",
        ] {
            assert_eq!(username(bad), None, "{bad:?}");
        }
        assert_eq!(display_name("  Ann  ").as_deref(), Some("Ann"));
        assert_eq!(display_name("   "), None);
        assert_eq!(display_name("a\u{7}b"), None);
        assert_eq!(avatar_color(UserId::new(6)), 2);
    }
}

/// A name in the website's languages.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LocalText {
    pub en: String,
    /// Traditional Chinese (the English name for a part without a Chinese
    /// one).
    #[serde(rename = "zhHant")]
    pub zh_hant: String,
}

/// Where an item was taken, by name: found from its location with the
/// program's offline place data (GeoNames).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaceNameView {
    /// The two most specific names (`Xinyi District, Taipei City`).
    pub short: LocalText,
    /// All of them, with the country (`Xinyi District, Taipei City,
    /// Taiwan`).
    pub full: LocalText,
    /// ISO 3166-1 alpha-2.
    pub country: String,
}

impl From<&PlaceLabel> for PlaceNameView {
    fn from(p: &PlaceLabel) -> Self {
        let text = |n: &icv_catalog::PlaceName| LocalText {
            en: n.en.clone(),
            zh_hant: n.zh_hant.clone().unwrap_or_else(|| n.en.clone()),
        };
        Self {
            short: text(&p.short),
            full: text(&p.full),
            country: p.country.clone(),
        }
    }
}
