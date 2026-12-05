//! iCloud accounts, their credentials, who may see them, and their
//! libraries (CloudKit zones).

use std::path::{Component, Path};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::audit::{self, Actor, AuditEntry, require_admin, role_of};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result, conflict_on_unique};
use crate::events::{self, EventDraft};
use crate::ids::{AccountId, LibraryId, NotificationId, UserId};
use crate::model::{
    AccessRole, AccountStatus, CkDatabase, LibraryKind, Realm, VaultMode, VaultPolicy, parse_word,
};
use crate::notifications;
use crate::scope::Viewer;
use crate::settings;
use crate::sql::parse_json;

/// Where a new account keeps what it backs up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountFolder<'a> {
    /// The account folder: photos, files and shared albums go in its fixed
    /// subfolders ([`PHOTOS_SUBFOLDER`], [`FILES_SUBFOLDER`],
    /// [`SHARED_ALBUMS_SUBFOLDER`]). `custom`: a person chose it instead
    /// of the default, so it stays where it is when the owner changes.
    Account { dir: &'a str, custom: bool },
    /// The older layout: a photos folder of its own (and, once files are
    /// turned on, a files folder of its own). Accounts linked before
    /// account folders were; the service moves them.
    Photos(&'a str),
}

/// The account folder's subfolder of the photos.
pub const PHOTOS_SUBFOLDER: &str = "photos";
/// The account folder's subfolder of the files (iCloud Drive).
pub const FILES_SUBFOLDER: &str = "files";
/// The account folder's subfolder of the shared albums.
pub const SHARED_ALBUMS_SUBFOLDER: &str = "shared-albums";

/// The photos and files folders of an account folder.
pub fn subfolders(base: &str) -> (String, String) {
    let base = base.trim_end_matches('/');
    (
        format!("{base}/{PHOTOS_SUBFOLDER}"),
        format!("{base}/{FILES_SUBFOLDER}"),
    )
}

/// A new iCloud account.
#[derive(Debug, Clone)]
pub struct NewAccount<'a> {
    pub display_name: &'a str,
    pub apple_id: &'a str,
    pub realm: Realm,
    /// Absolute path. Must not equal, contain or lie inside another
    /// account's folders.
    pub folder: AccountFolder<'a>,
    pub layout_template: &'a str,
    pub schedule: Value,
    pub filters: Value,
    pub options: Value,
    pub save_password: bool,
}

/// Changes to an account; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct AccountUpdate<'a> {
    pub display_name: Option<&'a str>,
    /// Points an account of the older layout at another photos folder
    /// (nothing is moved). Refused for an account with an account folder.
    pub backup_dir: Option<&'a str>,
    /// Points an account at another account folder (nothing is moved): its
    /// photos and files folders follow. The account's layout becomes the
    /// account folder's; the folder counts as chosen by a person.
    pub base_dir: Option<&'a str>,
    pub layout_template: Option<&'a str>,
    pub schedule: Option<Value>,
    pub filters: Option<Value>,
    pub options: Option<Value>,
    pub save_password: Option<bool>,
    pub enabled: Option<bool>,
    /// The switch for the account's shared albums.
    pub shared_albums: Option<bool>,
    /// Whether its shared albums follow iCloud's deletions (from now on).
    pub shared_follow: Option<bool>,
}

/// An account as stored, for its owner and the administrators.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: AccountId,
    pub display_name: String,
    pub apple_id: String,
    pub realm: Realm,
    pub backup_dir: String,
    pub layout_template: String,
    pub schedule: Value,
    pub filters: Value,
    pub options: Value,
    pub save_password: bool,
    pub enabled: bool,
    pub status: AccountStatus,
    pub status_detail: Option<String>,
    pub last_sync_at: Option<i64>,
    pub last_success_at: Option<i64>,
    pub owner: Option<UserId>,
    pub created_at: i64,
    /// What iCloud deletions do to the account's photos here.
    pub policy: VaultPolicy,
    /// Mirror mode: set while deletions wait for confirmation.
    pub deletions_held_at: Option<i64>,
    /// When the account entered its status.
    pub status_since: Option<i64>,
    /// Why it is in its status, as a code and its arguments (for the
    /// website to word); `status_detail` is technical English.
    pub status_code: Option<String>,
    pub status_args: Value,
    /// The last sign-in to Apple (password and code) for the account.
    pub signed_in_at: Option<i64>,
    /// When the trust of that sign-in is expected to run out (an estimate:
    /// Apple does not say).
    pub trust_expires_at: Option<i64>,
    /// Mirror mode: when it was turned on.
    pub mirror_since: Option<i64>,
    /// The last time a sign-in for the account went through the code from
    /// a trusted device (none for an imported session before its first).
    pub last_verified_at: Option<i64>,
    /// The account folder; `None` while the account has the older layout
    /// (then `backup_dir` and `files_dir` are folders of their own).
    pub base_dir: Option<String>,
    /// A person chose the account folder (not the default place).
    pub base_custom: bool,
    /// The files folder: `<base_dir>/files` with an account folder; with
    /// the older layout, set once files are turned on.
    pub files_dir: Option<String>,
    /// Its shared albums are synced (the account's switch).
    pub shared_albums: bool,
    /// Its shared albums follow iCloud's deletions, and since when.
    pub shared_follow: bool,
    pub shared_follow_since: Option<i64>,
}

impl Account {
    /// The shared-albums folder: `<base_dir>/shared-albums`. `None` while
    /// the account has the older layout (its shared albums are not synced
    /// then).
    pub fn shared_albums_dir(&self) -> Option<String> {
        shared_albums_dir_of(self.base_dir.as_deref())
    }
}

/// The shared-albums folder of an account folder.
pub fn shared_albums_dir_of(base: Option<&str>) -> Option<String> {
    base.map(|b| format!("{}/{SHARED_ALBUMS_SUBFOLDER}", b.trim_end_matches('/')))
}

/// An account as a viewer sees it in the album: no settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisibleAccount {
    pub id: AccountId,
    pub display_name: String,
    pub status: AccountStatus,
    pub last_success_at: Option<i64>,
    /// The viewing user's relation; `None` for an API token.
    pub role: Option<AccessRole>,
}

/// A stored secret of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedSecret {
    pub ciphertext: Vec<u8>,
    pub key_id: String,
    pub updated_at: i64,
}

/// One user's access to one account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub account: AccountId,
    pub user: UserId,
    pub role: AccessRole,
    /// Sees the account's files too (the owner always does).
    pub files: bool,
    pub granted_by: Option<UserId>,
    pub granted_at: i64,
}

/// A CloudKit zone as the sync engine found it.
#[derive(Debug, Clone)]
pub struct ZoneInput<'a> {
    pub database: CkDatabase,
    pub zone_name: &'a str,
    pub zone_owner: Option<&'a str>,
    pub zone_type: Option<&'a str>,
    pub kind: LibraryKind,
}

/// A library and its sync state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub id: LibraryId,
    pub account: AccountId,
    pub database: CkDatabase,
    pub zone_name: String,
    pub zone_owner: Option<String>,
    pub zone_type: Option<String>,
    pub kind: LibraryKind,
    pub sync_token: Option<String>,
    pub sync_token_at: Option<i64>,
    pub full_sync_at: Option<i64>,
    pub enumerating: bool,
    /// The generation of the latest full enumeration (the running one
    /// while [`Self::enumerating`]).
    pub enumeration: i64,
    pub info: Value,
    pub removed_at: Option<i64>,
}

/// The setting that lets users link their own Apple ID (default: on).
pub const SETTING_USERS_MAY_LINK: &str = "users_may_link_accounts";

/// Lexical check that no backup folder equals, contains or lies inside
/// another. Symbolic links are the server's to resolve before.
pub(crate) fn check_backup_dir(
    conn: &Connection,
    dir: &str,
    except: Option<AccountId>,
) -> Result<()> {
    check_dir(conn, dir, except, false)
}

/// As [`check_backup_dir`], for an account folder: none of the account's
/// own folders count (it is where they go).
pub(crate) fn check_account_dir(
    conn: &Connection,
    dir: &str,
    except: Option<AccountId>,
) -> Result<()> {
    check_dir(conn, dir, except, true)
}

pub(crate) fn check_absolute(dir: &str) -> Result<()> {
    let new = Path::new(dir);
    if !new.is_absolute()
        || new
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(Error::Invalid(
            "the backup folder must be an absolute path without . or ..".into(),
        ));
    }
    Ok(())
}

fn check_dir(conn: &Connection, dir: &str, except: Option<AccountId>, whole: bool) -> Result<()> {
    check_absolute(dir)?;
    let new = Path::new(dir);
    // Every account folder, photos folder and files folder (of any
    // account; for a photos folder the account's own files folder too:
    // photos and files never share or nest folders).
    let mut stmt = conn.prepare_cached(
        "SELECT id, backup_dir, 0 FROM accounts
         UNION ALL SELECT id, files_dir, 1 FROM accounts WHERE files_dir IS NOT NULL
         UNION ALL SELECT id, base_dir, 2 FROM accounts WHERE base_dir IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, AccountId>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    for row in rows {
        let (id, other, kind) = row?;
        if Some(id) == except && (whole || kind != 1) {
            continue;
        }
        let other = Path::new(&other);
        if new.starts_with(other) || other.starts_with(new) {
            return Err(Error::Conflict(
                "the backup folder overlaps another account's".into(),
            ));
        }
    }
    Ok(())
}

/// The folder columns of a new account: (base, photos, files, custom).
fn folder_columns(folder: AccountFolder<'_>) -> (Option<String>, String, Option<String>, bool) {
    match folder {
        AccountFolder::Account { dir, custom } => {
            let dir = dir.trim_end_matches('/');
            let (photos, files) = subfolders(dir);
            (Some(dir.to_owned()), photos, Some(files), custom)
        }
        AccountFolder::Photos(dir) => (None, dir.to_owned(), None, false),
    }
}

/// Checks the folder of a new account.
fn check_new_folder(conn: &Connection, folder: AccountFolder<'_>) -> Result<()> {
    match folder {
        AccountFolder::Account { dir, .. } => {
            check_account_dir(conn, dir.trim_end_matches('/'), None)
        }
        AccountFolder::Photos(dir) => check_backup_dir(conn, dir, None),
    }
}

/// Why nobody may give themself access to an account.
pub(crate) const SELF_GRANT: &str = "nobody may give themself access to an account";

/// Whether `user` is the actor themself: the user acting, or the super
/// administrator signed in as someone. The service is nobody.
pub(crate) fn is_self(actor: &Actor, user: UserId) -> bool {
    !actor.is_system() && (actor.user == Some(user) || actor.impersonator == Some(user))
}

pub(crate) fn owner_of(conn: &Connection, account: AccountId) -> Result<Option<UserId>> {
    Ok(conn
        .prepare_cached(
            "SELECT user_id FROM account_access WHERE account_id = ?1 AND role = 'owner'",
        )?
        .query_row([account], |r| r.get(0))
        .optional()?)
}

fn account_exists(conn: &Connection, account: AccountId) -> Result<()> {
    let found: Option<i64> = conn
        .prepare_cached("SELECT 1 FROM accounts WHERE id = ?1")?
        .query_row([account], |r| r.get(0))
        .optional()?;
    found.map(|_| ()).ok_or(Error::NotFound("account"))
}

/// Administrators, or the account's owner.
pub(crate) fn require_admin_or_owner(
    conn: &Connection,
    actor: &Actor,
    account: AccountId,
) -> Result<()> {
    if require_admin(conn, actor).is_ok() {
        return Ok(());
    }
    match actor.user {
        Some(u) if owner_of(conn, account)? == Some(u) && role_of(conn, u)?.is_some() => Ok(()),
        _ => Err(Error::Forbidden(
            "only administrators or the owner may do this",
        )),
    }
}

const ACCOUNT_COLUMNS: &str = "a.id, a.display_name, a.apple_id, a.realm, a.backup_dir,
     a.layout_template, a.schedule, a.filters, a.options, a.save_password, a.enabled, a.status,
     a.status_detail, a.last_sync_at, a.last_success_at,
     (SELECT g.user_id FROM account_access g WHERE g.account_id = a.id AND g.role = 'owner'),
     a.created_at, a.vault_mode, a.mirror_after_days, a.trash_days, a.deletions_held_at,
     a.status_since, a.status_code, a.status_args, a.signed_in_at, a.trust_expires_at,
     a.mirror_since, a.last_verified_at, a.base_dir, a.base_custom, a.files_dir,
     a.shared_albums, a.shared_follow, a.shared_follow_since";

fn account_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    let realm: String = r.get(3)?;
    let status: String = r.get(11)?;
    let json = |i: usize| -> rusqlite::Result<Value> {
        let t: Option<String> = r.get(i)?;
        Ok(parse_json(t.as_deref()))
    };
    Ok(Account {
        id: r.get(0)?,
        display_name: r.get(1)?,
        apple_id: r.get(2)?,
        realm: parse_word(&realm, Realm::parse)?,
        backup_dir: r.get(4)?,
        layout_template: r.get(5)?,
        schedule: json(6)?,
        filters: json(7)?,
        options: json(8)?,
        save_password: r.get(9)?,
        enabled: r.get(10)?,
        status: parse_word(&status, AccountStatus::parse)?,
        status_detail: r.get(12)?,
        last_sync_at: r.get(13)?,
        last_success_at: r.get(14)?,
        owner: r.get(15)?,
        created_at: r.get(16)?,
        policy: VaultPolicy {
            mode: parse_word(&r.get::<_, String>(17)?, VaultMode::parse)?,
            mirror_after_days: r.get(18)?,
            trash_days: r.get(19)?,
        },
        deletions_held_at: r.get(20)?,
        status_since: r.get(21)?,
        status_code: r.get(22)?,
        status_args: json(23)?,
        signed_in_at: r.get(24)?,
        trust_expires_at: r.get(25)?,
        mirror_since: r.get(26)?,
        last_verified_at: r.get(27)?,
        base_dir: r.get(28)?,
        base_custom: r.get(29)?,
        files_dir: r.get(30)?,
        shared_albums: r.get(31)?,
        shared_follow: r.get(32)?,
        shared_follow_since: r.get(33)?,
    })
}

const LIBRARY_COLUMNS: &str = "id, account_id, ck_database, zone_name, zone_owner, zone_type,
     kind, sync_token, sync_token_at, full_sync_at, enumerating, info, removed_at, enumeration";

fn library_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Library> {
    let db: String = r.get(2)?;
    let kind: String = r.get(6)?;
    let info: Option<String> = r.get(11)?;
    Ok(Library {
        id: r.get(0)?,
        account: r.get(1)?,
        database: parse_word(&db, CkDatabase::parse)?,
        zone_name: r.get(3)?,
        zone_owner: r.get(4)?,
        zone_type: r.get(5)?,
        kind: parse_word(&kind, LibraryKind::parse)?,
        sync_token: r.get(7)?,
        sync_token_at: r.get(8)?,
        full_sync_at: r.get(9)?,
        enumerating: r.get(10)?,
        info: parse_json(info.as_deref()),
        removed_at: r.get(12)?,
        enumeration: r.get(13)?,
    })
}

impl Writer<'_> {
    /// Adds an iCloud account owned by `owner`. Administrators may add one
    /// for anyone; a user may link their own while the setting
    /// [`SETTING_USERS_MAY_LINK`] allows it.
    pub fn create_account(
        &mut self,
        actor: &Actor,
        owner: UserId,
        account: &NewAccount<'_>,
        now: i64,
    ) -> Result<AccountId> {
        let tx = self.tx()?;
        if require_admin(&tx, actor).is_err() {
            let allowed: bool = settings::get(&tx, SETTING_USERS_MAY_LINK)?.unwrap_or(true);
            if actor.user != Some(owner) || !allowed || role_of(&tx, owner)?.is_none() {
                return Err(Error::Forbidden(
                    "only administrators may add accounts for others",
                ));
            }
        }
        if role_of(&tx, owner)?.is_none() {
            return Err(Error::NotFound("user"));
        }
        check_new_folder(&tx, account.folder)?;
        let (base, photos, files, custom) = folder_columns(account.folder);
        tx.execute(
            "INSERT INTO accounts (display_name, apple_id, realm, backup_dir, layout_template,
                                   schedule, filters, options, save_password, created_by,
                                   created_at, updated_at, base_dir, files_dir, base_custom)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12, ?13, ?14)",
            params![
                account.display_name,
                account.apple_id.trim(),
                account.realm,
                photos,
                account.layout_template,
                account.schedule.to_string(),
                account.filters.to_string(),
                account.options.to_string(),
                account.save_password,
                actor.user,
                now,
                base,
                files,
                custom
            ],
        )
        .map_err(|e| conflict_on_unique(e, "this Apple ID or backup folder is already used"))?;
        let id = AccountId::new(tx.last_insert_rowid());
        tx.execute(
            "INSERT INTO account_access (account_id, user_id, role, granted_by, granted_at)
             VALUES (?1, ?2, 'owner', ?3, ?4)",
            params![id, owner, actor.user, now],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("account.create")
                .target("account", id.get())
                .account(id)
                .detail(json!({ "owner": owner, "backup_dir": photos, "base_dir": base })),
            now,
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Adds an iCloud account without an owner. Only the service itself
    /// (its command line, before any user exists) may; an administrator
    /// assigns an owner later with [`Writer::grant_access`]. Until then
    /// nobody sees its photos (the server hands it to the super
    /// administrator as soon as there is one).
    pub fn create_unowned_account(
        &mut self,
        actor: &Actor,
        account: &NewAccount<'_>,
        now: i64,
    ) -> Result<AccountId> {
        if !actor.is_system() {
            return Err(Error::Forbidden(
                "only the service itself may add an account without an owner",
            ));
        }
        let tx = self.tx()?;
        check_new_folder(&tx, account.folder)?;
        let (base, photos, files, custom) = folder_columns(account.folder);
        tx.execute(
            "INSERT INTO accounts (display_name, apple_id, realm, backup_dir, layout_template,
                                   schedule, filters, options, save_password, created_at,
                                   updated_at, base_dir, files_dir, base_custom)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11, ?12, ?13)",
            params![
                account.display_name,
                account.apple_id.trim(),
                account.realm,
                photos,
                account.layout_template,
                account.schedule.to_string(),
                account.filters.to_string(),
                account.options.to_string(),
                account.save_password,
                now,
                base,
                files,
                custom
            ],
        )
        .map_err(|e| conflict_on_unique(e, "this Apple ID or backup folder is already used"))?;
        let id = AccountId::new(tx.last_insert_rowid());
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("account.create")
                .target("account", id.get())
                .account(id)
                .detail(json!({ "owner": null, "backup_dir": photos, "base_dir": base })),
            now,
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Changes an account's settings. Administrators or the owner.
    pub fn update_account(
        &mut self,
        actor: &Actor,
        account: AccountId,
        update: &AccountUpdate<'_>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        account_exists(&tx, account)?;
        require_admin_or_owner(&tx, actor, account)?;
        if let Some(dir) = update.backup_dir {
            let base: Option<String> = tx.query_row(
                "SELECT base_dir FROM accounts WHERE id = ?1",
                [account],
                |r| r.get(0),
            )?;
            if base.is_some() || update.base_dir.is_some() {
                return Err(Error::Invalid(
                    "the account has an account folder; change that instead".into(),
                ));
            }
            check_backup_dir(&tx, dir, Some(account))?;
        }
        if let Some(dir) = update.base_dir {
            let dir = dir.trim_end_matches('/');
            check_account_dir(&tx, dir, Some(account))?;
            let (photos, files) = subfolders(dir);
            tx.execute(
                "UPDATE accounts SET base_dir = ?2, base_custom = 1, backup_dir = ?3,
                                     files_dir = ?4
                 WHERE id = ?1",
                params![account, dir, photos, files],
            )
            .map_err(|e| conflict_on_unique(e, "this folder is already used"))?;
        }
        tx.execute(
            "UPDATE accounts SET
                 display_name    = coalesce(?2, display_name),
                 backup_dir      = coalesce(?3, backup_dir),
                 layout_template = coalesce(?4, layout_template),
                 schedule        = coalesce(?5, schedule),
                 filters         = coalesce(?6, filters),
                 options         = coalesce(?7, options),
                 save_password   = coalesce(?8, save_password),
                 enabled         = coalesce(?9, enabled),
                 shared_albums   = coalesce(?11, shared_albums),
                 shared_follow_since = CASE
                     WHEN ?12 IS NULL THEN shared_follow_since
                     WHEN ?12 = 0 THEN NULL
                     WHEN shared_follow = 1 THEN shared_follow_since
                     ELSE ?10 END,
                 shared_follow   = coalesce(?12, shared_follow),
                 updated_at      = ?10
             WHERE id = ?1",
            params![
                account,
                update.display_name,
                update.backup_dir,
                update.layout_template,
                update.schedule.as_ref().map(Value::to_string),
                update.filters.as_ref().map(Value::to_string),
                update.options.as_ref().map(Value::to_string),
                update.save_password,
                update.enabled,
                now,
                update.shared_albums,
                update.shared_follow
            ],
        )
        .map_err(|e| conflict_on_unique(e, "this backup folder is already used"))?;
        if update.save_password == Some(false) {
            tx.execute(
                "DELETE FROM account_secrets WHERE account_id = ?1 AND kind = 'password'",
                [account],
            )?;
        }
        if update.shared_follow == Some(false) {
            // Nothing waits to be followed any more.
            tx.execute(
                "UPDATE shared_albums SET held_at = NULL, held_items = NULL, held_whole = 0,
                     updated_at = ?2
                 WHERE account_id = ?1 AND held_at IS NOT NULL",
                params![account, now],
            )?;
        }
        let mut changed = serde_json::Map::new();
        for (k, set) in [
            ("display_name", update.display_name.is_some()),
            ("backup_dir", update.backup_dir.is_some()),
            ("base_dir", update.base_dir.is_some()),
            ("layout_template", update.layout_template.is_some()),
            ("schedule", update.schedule.is_some()),
            ("filters", update.filters.is_some()),
            ("options", update.options.is_some()),
            ("save_password", update.save_password.is_some()),
            ("enabled", update.enabled.is_some()),
            ("shared_albums", update.shared_albums.is_some()),
            ("shared_follow", update.shared_follow.is_some()),
        ] {
            if set {
                changed.insert(k.into(), Value::Bool(true));
            }
        }
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("account.update")
                .target("account", account.get())
                .account(account)
                .detail(Value::Object(changed)),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Removes an account and everything the catalog knows about it. The
    /// files in its backup folder are not touched. Administrators only.
    pub fn delete_account(&mut self, actor: &Actor, account: AccountId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        require_admin(&tx, actor)?;
        account_exists(&tx, account)?;
        // Written first, while its name can still be read.
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("account.delete")
                .target("account", account.get())
                .account(account),
            now,
        )?;
        tx.execute("DELETE FROM accounts WHERE id = ?1", [account])?;
        tx.commit()?;
        Ok(())
    }

    /// Records an account's state. Entering [`AccountStatus::NeedsReauth`]
    /// writes the `account.needs_reauth` event and notifies the owner and
    /// the administrators.
    pub fn set_account_status(
        &mut self,
        account: AccountId,
        status: AccountStatus,
        detail: Option<&str>,
        now: i64,
    ) -> Result<()> {
        self.set_account_state(account, status, None, &Value::Null, detail, now)
    }

    /// Records an account's state with the reason as a code and its
    /// arguments (for the website to word) and technical English `detail`.
    /// Entering [`AccountStatus::NeedsReauth`] writes the
    /// `account.needs_reauth` event and notifies the owner and the
    /// administrators; the notification holds the code and arguments, not
    /// a sentence.
    pub fn set_account_state(
        &mut self,
        account: AccountId,
        status: AccountStatus,
        code: Option<&str>,
        args: &Value,
        detail: Option<&str>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        let old: Option<String> = tx
            .prepare_cached("SELECT status FROM accounts WHERE id = ?1")?
            .query_row([account], |r| r.get(0))
            .optional()?;
        let old = old.ok_or(Error::NotFound("account"))?;
        let args_text = (!args.is_null()).then(|| args.to_string());
        tx.execute(
            "UPDATE accounts SET status = ?2, status_detail = ?3, status_code = ?4,
                 status_args = ?5, updated_at = ?6 WHERE id = ?1",
            params![account, status, detail, code, args_text, now],
        )?;
        if status == AccountStatus::NeedsReauth && old != status.as_str() {
            events::emit(
                &tx,
                &EventDraft {
                    kind: events::ACCOUNT_NEEDS_REAUTH,
                    account: Some(account),
                    asset: None,
                    run: None,
                    hidden: false,
                    payload: json!({ "account": account, "code": code }),
                },
                now,
            )?;
            notifications::notify_account(
                &tx,
                account,
                "account.needs_reauth",
                "warning",
                &json!({ "code": code, "args": args }),
                now,
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Turns an account off (its syncs stop) or on again. Its status is
    /// kept, so it comes back as it was (`needs_reauth` included); the
    /// server shows a turned-off account as `disabled`. Administrators or
    /// the owner (the server lets only administrators); audited.
    pub fn set_account_enabled(
        &mut self,
        actor: &Actor,
        account: AccountId,
        enabled: bool,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        account_exists(&tx, account)?;
        require_admin_or_owner(&tx, actor, account)?;
        tx.execute(
            "UPDATE accounts SET enabled = ?2, updated_at = ?3 WHERE id = ?1",
            params![account, enabled, now],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new(if enabled {
                "account.enable"
            } else {
                "account.disable"
            })
            .target("account", account.get())
            .account(account),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Someone signed in to Apple for the account again (password and,
    /// unless trust allowed skipping it, the code): it may sync again. A
    /// disabled account stays disabled. `with_code`: the sign-in went
    /// through the code from a trusted device (then it is the account's
    /// last verification). Its unread `account.needs_reauth` notifications
    /// are marked read; they are returned, with their users.
    pub fn record_account_sign_in(
        &mut self,
        actor: &Actor,
        account: AccountId,
        trust_expires_at: Option<i64>,
        with_code: bool,
        now: i64,
    ) -> Result<Vec<(UserId, NotificationId)>> {
        let tx = self.tx()?;
        account_exists(&tx, account)?;
        tx.execute(
            "UPDATE accounts SET
                 status = CASE WHEN status IN ('needs_reauth', 'error')
                               THEN CASE WHEN last_success_at IS NULL THEN 'new' ELSE 'ok' END
                               ELSE status END,
                 status_code = CASE WHEN status IN ('needs_reauth', 'error') THEN NULL
                                    ELSE status_code END,
                 status_args = CASE WHEN status IN ('needs_reauth', 'error') THEN NULL
                                    ELSE status_args END,
                 status_detail = CASE WHEN status IN ('needs_reauth', 'error') THEN NULL
                                      ELSE status_detail END,
                 signed_in_at = ?2,
                 trust_expires_at = coalesce(?3, trust_expires_at),
                 last_verified_at = CASE WHEN ?4 THEN ?2 ELSE last_verified_at END,
                 updated_at = ?2
             WHERE id = ?1",
            params![account, now, trust_expires_at, with_code],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("account.sign_in")
                .target("account", account.get())
                .account(account),
            now,
        )?;
        // Its "needs signing in" notifications no longer need anything.
        let mut resolved = Vec::new();
        {
            let mut stmt = tx.prepare(
                "UPDATE notifications SET read_at = ?2
                 WHERE account_id = ?1 AND kind = 'account.needs_reauth' AND read_at IS NULL
                 RETURNING user_id, id",
            )?;
            let rows = stmt.query_map(params![account, now], |r| Ok((r.get(0)?, r.get(1)?)))?;
            for row in rows {
                resolved.push(row?);
            }
        }
        tx.commit()?;
        Ok(resolved)
    }

    /// Stores (or replaces) a sealed secret of an account.
    pub fn put_account_secret(
        &mut self,
        account: AccountId,
        kind: &str,
        ciphertext: &[u8],
        key_id: &str,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        account_exists(&tx, account)?;
        tx.execute(
            "INSERT INTO account_secrets (account_id, kind, ciphertext, key_id, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (account_id, kind) DO UPDATE SET ciphertext = excluded.ciphertext,
                 key_id = excluded.key_id, updated_at = excluded.updated_at",
            params![account, kind, ciphertext, key_id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_account_secret(&mut self, account: AccountId, kind: &str) -> Result<bool> {
        let tx = self.tx()?;
        let n = tx.execute(
            "DELETE FROM account_secrets WHERE account_id = ?1 AND kind = ?2",
            params![account, kind],
        )?;
        tx.commit()?;
        Ok(n > 0)
    }

    /// Gives `user` access to an account's photos, or changes it.
    ///
    /// Administrators may grant any role. The owner may add viewers. Making
    /// someone owner turns the previous owner into a viewer. Nobody gives
    /// themself access, administrators included (nor the super
    /// administrator signed in as someone, to either of the two); only the
    /// service does, handing ownerless accounts to the super administrator.
    /// Every grant is written to the audit log: a new owner as
    /// `account.owner_change` (with the owner before, now a viewer), others
    /// as `access.grant`. (Older logs also hold `access.self_grant`.)
    pub fn grant_access(
        &mut self,
        actor: &Actor,
        account: AccountId,
        user: UserId,
        role: AccessRole,
        now: i64,
    ) -> Result<()> {
        if is_self(actor, user) {
            return Err(Error::Forbidden(SELF_GRANT));
        }
        let tx = self.tx()?;
        account_exists(&tx, account)?;
        if role == AccessRole::Owner {
            require_admin(&tx, actor)?;
        } else {
            require_admin_or_owner(&tx, actor, account)?;
        }
        if role_of(&tx, user)?.is_none() {
            return Err(Error::NotFound("user"));
        }
        let previous: Option<String> = tx
            .prepare_cached(
                "SELECT role FROM account_access WHERE account_id = ?1 AND user_id = ?2",
            )?
            .query_row(params![account, user], |r| r.get(0))
            .optional()?;
        if previous.as_deref() == Some("owner") && role == AccessRole::Viewer {
            return Err(Error::Conflict(
                "make someone else owner first; an account keeps one owner".into(),
            ));
        }
        // The owner before, who stays a viewer, by the name people see.
        let before: Option<(UserId, String)> = if role == AccessRole::Owner {
            tx.query_row(
                "SELECT g.user_id, coalesce(nullif(u.display_name, ''), u.username)
                 FROM account_access g JOIN users u ON u.id = g.user_id
                 WHERE g.account_id = ?1 AND g.role = 'owner' AND g.user_id != ?2",
                params![account, user],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        } else {
            None
        };
        if role == AccessRole::Owner {
            // The owner before stays a viewer of both the photos and the
            // files, so nobody loses sight of anything unasked.
            tx.execute(
                "UPDATE account_access SET role = 'viewer', files = 1
                 WHERE account_id = ?1 AND role = 'owner'",
                [account],
            )?;
        }
        tx.execute(
            "INSERT INTO account_access (account_id, user_id, role, granted_by, granted_at, files)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (account_id, user_id) DO UPDATE SET role = excluded.role,
                 granted_by = excluded.granted_by, granted_at = excluded.granted_at,
                 files = CASE WHEN excluded.role = 'owner' THEN 1 ELSE files END",
            params![
                account,
                user,
                role,
                actor.user,
                now,
                role == AccessRole::Owner
            ],
        )?;
        let entry = if role == AccessRole::Owner {
            AuditEntry::new("account.owner_change").detail(json!({
                "role": role,
                "previous": previous,
                "previousOwnerId": before.as_ref().map(|b| b.0),
                "previousOwnerName": before.as_ref().map(|b| b.1.clone()),
                "previousOwnerIsViewer": before.is_some(),
            }))
        } else {
            AuditEntry::new("access.grant").detail(json!({ "role": role, "previous": previous }))
        };
        audit::record(
            &tx,
            actor,
            &entry.target("user", user.get()).account(account),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Takes a user's access to an account away. The owner cannot be
    /// removed this way (transfer ownership first). Administrators, the
    /// owner (for viewers), or a viewer leaving.
    pub fn revoke_access(
        &mut self,
        actor: &Actor,
        account: AccountId,
        user: UserId,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        account_exists(&tx, account)?;
        if actor.user != Some(user) {
            require_admin_or_owner(&tx, actor, account)?;
        }
        let previous: Option<String> = tx
            .prepare_cached(
                "SELECT role FROM account_access WHERE account_id = ?1 AND user_id = ?2",
            )?
            .query_row(params![account, user], |r| r.get(0))
            .optional()?;
        match previous.as_deref() {
            None => return Ok(false),
            Some("owner") => {
                return Err(Error::Conflict(
                    "the owner cannot be removed; transfer ownership first".into(),
                ));
            }
            Some(_) => {}
        }
        tx.execute(
            "DELETE FROM account_access WHERE account_id = ?1 AND user_id = ?2",
            params![account, user],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("access.revoke")
                .target("user", user.get())
                .account(account),
            now,
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Records a zone the sync engine found and returns its library.
    pub fn upsert_library(
        &mut self,
        account: AccountId,
        zone: &ZoneInput<'_>,
        now: i64,
    ) -> Result<LibraryId> {
        let tx = self.tx()?;
        account_exists(&tx, account)?;
        let id: LibraryId = tx.query_row(
            "INSERT INTO libraries (account_id, ck_database, zone_name, zone_owner, zone_type, kind,
                                    created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT (account_id, ck_database, zone_name) DO UPDATE SET
                 zone_owner = coalesce(excluded.zone_owner, zone_owner),
                 zone_type = coalesce(excluded.zone_type, zone_type),
                 kind = excluded.kind, removed_at = NULL, updated_at = excluded.updated_at
             RETURNING id",
            params![
                account,
                zone.database,
                zone.zone_name,
                zone.zone_owner,
                zone.zone_type,
                zone.kind,
                now
            ],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// The zone is no longer listed. Its photos stay in the catalog.
    pub fn mark_library_removed(&mut self, library: LibraryId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE libraries SET removed_at = coalesce(removed_at, ?2), updated_at = ?2 WHERE id = ?1",
            params![library, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// iCloud rejected the zone's token: forget it so the next sync
    /// enumerates the zone again.
    pub fn reset_library_token(&mut self, library: LibraryId, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE libraries SET sync_token = NULL, sync_token_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![library, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Saves the change token of a whole CloudKit database.
    pub fn set_database_token(
        &mut self,
        account: AccountId,
        database: CkDatabase,
        token: Option<&str>,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        match token {
            Some(t) => tx.execute(
                "INSERT INTO database_tokens (account_id, ck_database, token, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (account_id, ck_database) DO UPDATE SET token = excluded.token,
                     updated_at = excluded.updated_at",
                params![account, database, t, now],
            )?,
            None => tx.execute(
                "DELETE FROM database_tokens WHERE account_id = ?1 AND ck_database = ?2",
                params![account, database],
            )?,
        };
        tx.commit()?;
        Ok(())
    }
}

impl Reader<'_> {
    /// An account with its settings. For administrators and the owner; the
    /// server checks.
    pub fn account(&self, id: AccountId) -> Result<Option<Account>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {ACCOUNT_COLUMNS} FROM accounts a WHERE a.id = ?1"
            ))?
            .query_row([id], account_from_row)
            .optional()?)
        })
    }

    /// All accounts. For administrators.
    pub fn accounts(&self) -> Result<Vec<Account>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {ACCOUNT_COLUMNS} FROM accounts a ORDER BY a.display_name, a.id"
            ))?;
            Ok(stmt
                .query_map([], account_from_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The accounts a viewer may see photos of, for the account filter.
    pub fn visible_account_list(&self, viewer: &Viewer) -> Result<Vec<VisibleAccount>> {
        self.scoped(viewer, |c, scope| {
            let mut out = Vec::with_capacity(scope.accounts.len());
            let mut stmt = c.prepare_cached(
                "SELECT a.id, a.display_name, a.status, a.last_success_at,
                        (SELECT g.role FROM account_access g WHERE g.account_id = a.id AND g.user_id = ?2)
                 FROM accounts a WHERE a.id = ?1",
            )?;
            for account in &scope.accounts {
                let row = stmt.query_row(params![account, viewer.user()], |r| {
                    let status: String = r.get(2)?;
                    let role: Option<String> = r.get(4)?;
                    Ok(VisibleAccount {
                        id: r.get(0)?,
                        display_name: r.get(1)?,
                        status: parse_word(&status, AccountStatus::parse)?,
                        last_success_at: r.get(3)?,
                        role: role
                            .map(|w| parse_word(&w, AccessRole::parse))
                            .transpose()?,
                    })
                })?;
                out.push(row);
            }
            Ok(out)
        })
    }

    /// The accounts a user owns. For "my accounts" and notifications.
    pub fn owned_accounts(&self, user: UserId) -> Result<Vec<AccountId>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT account_id FROM account_access WHERE user_id = ?1 AND role = 'owner'
                 ORDER BY account_id",
            )?;
            Ok(stmt
                .query_map([user], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// A sealed secret of an account, for the code that decrypts it.
    pub fn account_secret(&self, account: AccountId, kind: &str) -> Result<Option<SealedSecret>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT ciphertext, key_id, updated_at FROM account_secrets
                 WHERE account_id = ?1 AND kind = ?2",
            )?
            .query_row(params![account, kind], |r| {
                Ok(SealedSecret {
                    ciphertext: r.get(0)?,
                    key_id: r.get(1)?,
                    updated_at: r.get(2)?,
                })
            })
            .optional()?)
        })
    }

    /// How many sealed secrets the catalog holds (second factors, account
    /// credentials, webhook keys, channel settings). While there are any,
    /// the master key that sealed them must not be replaced by a new one.
    pub fn sealed_secret_count(&self) -> Result<i64> {
        self.snapshot(|c| {
            Ok(c.query_row(
                "SELECT (SELECT count(*) FROM user_totp) + (SELECT count(*) FROM account_secrets)
                      + (SELECT count(*) FROM integrations)
                      + (SELECT count(*) FROM notification_channels)",
                [],
                |r| r.get(0),
            )?)
        })
    }

    /// Who may see an account.
    pub fn account_grants(&self, account: AccountId) -> Result<Vec<Grant>> {
        self.grants("account_id", account.get())
    }

    /// Which accounts a user may see.
    pub fn user_grants(&self, user: UserId) -> Result<Vec<Grant>> {
        self.grants("user_id", user.get())
    }

    fn grants(&self, column: &str, id: i64) -> Result<Vec<Grant>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT account_id, user_id, role, granted_by, granted_at, files FROM account_access
                 WHERE {column} = ?1 ORDER BY account_id, user_id"
            ))?;
            Ok(stmt
                .query_map([id], |r| {
                    let role: String = r.get(2)?;
                    Ok(Grant {
                        account: r.get(0)?,
                        user: r.get(1)?,
                        role: parse_word(&role, AccessRole::parse)?,
                        granted_by: r.get(3)?,
                        granted_at: r.get(4)?,
                        files: role == "owner" || r.get::<_, bool>(5)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// An account's libraries.
    pub fn libraries(&self, account: AccountId) -> Result<Vec<Library>> {
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {LIBRARY_COLUMNS} FROM libraries WHERE account_id = ?1 ORDER BY id"
            ))?;
            Ok(stmt
                .query_map([account], library_from_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn library(&self, id: LibraryId) -> Result<Option<Library>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {LIBRARY_COLUMNS} FROM libraries WHERE id = ?1"
            ))?
            .query_row([id], library_from_row)
            .optional()?)
        })
    }

    /// The saved change token of a CloudKit database.
    pub fn database_token(
        &self,
        account: AccountId,
        database: CkDatabase,
    ) -> Result<Option<String>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT token FROM database_tokens WHERE account_id = ?1 AND ck_database = ?2",
            )?
            .query_row(params![account, database], |r| r.get(0))
            .optional()?)
        })
    }

    /// Libraries of the accounts a viewer may see (the "shared library"
    /// section of the album).
    pub fn visible_libraries(&self, viewer: &Viewer) -> Result<Vec<Library>> {
        self.scoped(viewer, |c, scope| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {LIBRARY_COLUMNS} FROM libraries WHERE id = ?1"
            ))?;
            let mut out = Vec::new();
            for l in &scope.libraries {
                let mut lib = stmt.query_row([l.id], library_from_row)?;
                // Sync state is not the viewer's business.
                lib.sync_token = None;
                out.push(lib);
            }
            Ok(out)
        })
    }
}
