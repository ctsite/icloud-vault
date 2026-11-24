//! Passkeys: the WebAuthn credentials users sign in or confirm with.
//!
//! The catalog keeps what checking an assertion needs (the public key, the
//! signature counter, the backup-eligible flag) and what the website shows
//! (name, transports, backed-up flag, times), bound to the host name the
//! passkey was made for. Verifying the WebAuthn answers is the server's.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::audit::{self, Actor, AuditEntry, require_admin, require_self_or_system, super_admin};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::ids::UserId;

/// A stored passkey.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passkey {
    pub user_id: UserId,
    pub credential_id: Vec<u8>,
    /// The COSE public key as the authenticator gave it.
    pub public_key: Vec<u8>,
    /// Its COSE algorithm (-7, -8 or -257).
    pub alg: i64,
    pub sign_count: u32,
    pub transports: Vec<String>,
    pub backup_eligible: bool,
    pub backed_up: bool,
    pub aaguid: Option<Vec<u8>>,
    /// The host name it was made for.
    pub rp_id: String,
    pub name: String,
    pub user_handle: Vec<u8>,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

/// A passkey to store.
#[derive(Debug, Clone)]
pub struct NewPasskey<'a> {
    pub credential_id: &'a [u8],
    pub public_key: &'a [u8],
    pub alg: i64,
    pub sign_count: u32,
    pub transports: &'a [String],
    pub backup_eligible: bool,
    pub backed_up: bool,
    pub aaguid: Option<&'a [u8]>,
    pub rp_id: &'a str,
    pub name: &'a str,
}

/// Why a passkey could not be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddRefused {
    /// That credential id is stored already (for anyone).
    AlreadyRegistered,
    /// The user has the most passkeys allowed.
    Limit,
}

/// How many passkeys there are, for administrators.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PasskeySummary {
    pub count: i64,
    pub users: i64,
    /// By host name, most first.
    pub hosts: Vec<(String, i64)>,
}

const COLUMNS: &str = "user_id, credential_id, public_key, alg, sign_count, transports, \
    backup_eligible, backed_up, aaguid, rp_id, name, user_handle, created_at, last_used_at";

fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Passkey> {
    let transports: String = r.get(5)?;
    let count: i64 = r.get(4)?;
    Ok(Passkey {
        user_id: r.get(0)?,
        credential_id: r.get(1)?,
        public_key: r.get(2)?,
        alg: r.get(3)?,
        sign_count: u32::try_from(count).unwrap_or(u32::MAX),
        transports: serde_json::from_str(&transports).unwrap_or_default(),
        backup_eligible: r.get(6)?,
        backed_up: r.get(7)?,
        aaguid: r.get(8)?,
        rp_id: r.get(9)?,
        name: r.get(10)?,
        user_handle: r.get(11)?,
        created_at: r.get(12)?,
        last_used_at: r.get(13)?,
    })
}

fn passkeys_of(conn: &Connection, user: UserId) -> Result<Vec<Passkey>> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM user_passkeys WHERE user_id = ?1 ORDER BY created_at DESC, id DESC"
    ))?;
    let rows = st.query_map([user], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl Reader<'_> {
    /// A user's passkeys, newest first.
    pub fn passkeys(&self, user: UserId) -> Result<Vec<Passkey>> {
        self.snapshot(|c| passkeys_of(c, user))
    }

    /// The passkey with this credential id, whoever's it is.
    pub fn passkey(&self, credential_id: &[u8]) -> Result<Option<Passkey>> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM user_passkeys WHERE credential_id = ?1"
            ))?
            .query_row([credential_id], from_row)
            .optional()?)
        })
    }

    /// The WebAuthn user handle of a user, if one was made.
    pub fn webauthn_user_handle(&self, user: UserId) -> Result<Option<Vec<u8>>> {
        self.snapshot(|c| {
            Ok(
                c.prepare_cached("SELECT webauthn_user_handle FROM users WHERE id = ?1")?
                    .query_row([user], |r| r.get::<_, Option<Vec<u8>>>(0))
                    .optional()?
                    .flatten(),
            )
        })
    }

    /// Every user's passkeys counted, and by host name.
    pub fn passkey_summary(&self) -> Result<PasskeySummary> {
        self.snapshot(|c| {
            let (count, users) = c.query_row(
                "SELECT count(*), count(DISTINCT user_id) FROM user_passkeys",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let mut st = c.prepare_cached(
                "SELECT rp_id, count(*) FROM user_passkeys GROUP BY rp_id
                 ORDER BY count(*) DESC, rp_id",
            )?;
            let hosts = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(PasskeySummary {
                count,
                users,
                hosts,
            })
        })
    }
}

impl Writer<'_> {
    /// The user's WebAuthn user handle; `new` becomes it when the user has
    /// none yet.
    pub fn ensure_webauthn_user_handle(&mut self, user: UserId, new: &[u8]) -> Result<Vec<u8>> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE users SET webauthn_user_handle = ?2
             WHERE id = ?1 AND webauthn_user_handle IS NULL",
            params![user, new],
        )?;
        let handle: Option<Option<Vec<u8>>> = tx
            .query_row(
                "SELECT webauthn_user_handle FROM users WHERE id = ?1",
                [user],
                |r| r.get(0),
            )
            .optional()?;
        tx.commit()?;
        handle.flatten().ok_or(Error::NotFound("user"))
    }

    /// Stores a passkey of `user` (the actor, who added it), unless its
    /// credential id is stored already or the user has `max` passkeys.
    /// Audited as `passkey.add`.
    pub fn add_passkey(
        &mut self,
        actor: &Actor,
        user: UserId,
        key: &NewPasskey<'_>,
        max: usize,
        now: i64,
    ) -> Result<std::result::Result<(), AddRefused>> {
        let tx = self.tx()?;
        let handle: Option<Vec<u8>> = tx
            .query_row(
                "SELECT webauthn_user_handle FROM users WHERE id = ?1",
                [user],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound("user"))?;
        let handle = handle.ok_or_else(|| Error::Invalid("the user has no user handle".into()))?;
        let taken: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM user_passkeys WHERE credential_id = ?1)",
            [key.credential_id],
            |r| r.get(0),
        )?;
        if taken {
            return Ok(Err(AddRefused::AlreadyRegistered));
        }
        let have: i64 = tx.query_row(
            "SELECT count(*) FROM user_passkeys WHERE user_id = ?1",
            [user],
            |r| r.get(0),
        )?;
        if usize::try_from(have).unwrap_or(usize::MAX) >= max {
            return Ok(Err(AddRefused::Limit));
        }
        tx.execute(
            "INSERT INTO user_passkeys (user_id, credential_id, public_key, alg, sign_count,
                 transports, backup_eligible, backed_up, aaguid, rp_id, name, user_handle,
                 created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                user,
                key.credential_id,
                key.public_key,
                key.alg,
                i64::from(key.sign_count),
                serde_json::to_string(key.transports)?,
                key.backup_eligible,
                key.backed_up,
                key.aaguid,
                key.rp_id,
                key.name,
                handle,
                now
            ],
        )?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("passkey.add")
                .target("user", user.get())
                .detail(json!({ "name": key.name, "rpId": key.rp_id })),
            now,
        )?;
        tx.commit()?;
        Ok(Ok(()))
    }

    /// Records a use of a passkey: the new signature counter (only if the
    /// stored one is still `seen`, so two uses at once cannot both pass)
    /// and backed-up flag. Returns false when the counter moved meanwhile
    /// or the passkey is gone.
    pub fn record_passkey_use(
        &mut self,
        credential_id: &[u8],
        seen: u32,
        sign_count: u32,
        backed_up: bool,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE user_passkeys SET sign_count = ?3, backed_up = ?4, last_used_at = ?5
             WHERE credential_id = ?1 AND sign_count = ?2",
            params![
                credential_id,
                i64::from(seen),
                i64::from(sign_count),
                backed_up,
                now
            ],
        )?;
        tx.commit()?;
        Ok(n == 1)
    }

    /// Renames one of `user`'s passkeys. False when it is not theirs.
    pub fn rename_passkey(
        &mut self,
        user: UserId,
        credential_id: &[u8],
        name: &str,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let n = tx.execute(
            "UPDATE user_passkeys SET name = ?3 WHERE user_id = ?1 AND credential_id = ?2",
            params![user, credential_id, name],
        )?;
        tx.commit()?;
        Ok(n == 1)
    }

    /// Removes one of the actor's own passkeys. False when it is not
    /// theirs. Audited as `passkey.remove`.
    pub fn remove_own_passkey(
        &mut self,
        actor: &Actor,
        user: UserId,
        credential_id: &[u8],
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        require_self_or_system(actor, user)?;
        let name: Option<String> = tx
            .query_row(
                "DELETE FROM user_passkeys WHERE user_id = ?1 AND credential_id = ?2
                 RETURNING name",
                params![user, credential_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(name) = name else {
            return Ok(false);
        };
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("passkey.remove")
                .target("user", user.get())
                .detail(json!({ "name": name })),
            now,
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Removes every passkey of a user: administrators (or the system, from
    /// the host), and nobody but the super administrator themselves (or
    /// the system) for the super administrator's. Returns how many.
    /// Audited as `passkey.remove_all`.
    pub fn remove_user_passkeys(&mut self, actor: &Actor, user: UserId, now: i64) -> Result<u64> {
        let tx = self.tx()?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM users WHERE id = ?1)",
            [user],
            |r| r.get(0),
        )?;
        if !exists {
            return Err(Error::NotFound("user"));
        }
        if actor.user != Some(user) {
            require_admin(&tx, actor)?;
        }
        if super_admin(&tx)? == Some(user) {
            require_self_or_system(actor, user)?;
        }
        let n = tx.execute("DELETE FROM user_passkeys WHERE user_id = ?1", [user])?;
        audit::record(
            &tx,
            actor,
            &AuditEntry::new("passkey.remove_all")
                .target("user", user.get())
                .detail(json!({ "count": n })),
            now,
        )?;
        tx.commit()?;
        Ok(n as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, NewUser, Role};

    fn user(c: &Catalog, name: &str, role: Role) -> UserId {
        c.writer()
            .unwrap()
            .create_user(
                &Actor::system(),
                &NewUser {
                    username: name,
                    display_name: name,
                    password_hash: None,
                    role,
                    locale: None,
                    must_change_password: false,
                },
                1,
            )
            .unwrap()
    }

    fn key<'a>(id: &'a [u8], rp: &'a str) -> NewPasskey<'a> {
        NewPasskey {
            credential_id: id,
            public_key: b"cose",
            alg: -7,
            sign_count: 3,
            transports: &[],
            backup_eligible: true,
            backed_up: false,
            aaguid: None,
            rp_id: rp,
            name: "Mac",
        }
    }

    #[test]
    fn passkeys_are_kept_per_user_with_limits_and_protections() {
        let c = Catalog::open_in_memory().unwrap();
        let root = user(&c, "root", Role::SuperAdmin);
        let ada = user(&c, "ada", Role::Admin);
        let ann = user(&c, "ann", Role::User);
        let me = Actor::user(ann);
        // A handle first, made once.
        let h = c
            .writer()
            .unwrap()
            .ensure_webauthn_user_handle(ann, &[7; 32])
            .unwrap();
        assert_eq!(h, vec![7; 32]);
        let again = c
            .writer()
            .unwrap()
            .ensure_webauthn_user_handle(ann, &[8; 32])
            .unwrap();
        assert_eq!(again, h);
        // Adding: once per credential id, at most `max`.
        let mut w = c.writer().unwrap();
        assert_eq!(
            w.add_passkey(&me, ann, &key(b"a", "nas.example"), 2, 5)
                .unwrap(),
            Ok(())
        );
        assert_eq!(
            w.add_passkey(&me, ann, &key(b"a", "nas.example"), 2, 5)
                .unwrap(),
            Err(AddRefused::AlreadyRegistered)
        );
        assert_eq!(
            w.add_passkey(&me, ann, &key(b"b", "other.example"), 2, 6)
                .unwrap(),
            Ok(())
        );
        assert_eq!(
            w.add_passkey(&me, ann, &key(b"c", "nas.example"), 2, 7)
                .unwrap(),
            Err(AddRefused::Limit)
        );
        drop(w);
        let r = c.reader().unwrap();
        let list = r.passkeys(ann).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].credential_id, b"b");
        assert_eq!(list[0].user_handle, h);
        assert_eq!(
            r.passkey_summary().unwrap(),
            PasskeySummary {
                count: 2,
                users: 1,
                hosts: vec![("nas.example".into(), 1), ("other.example".into(), 1)],
            }
        );
        drop(r);
        // A use moves the counter once.
        let mut w = c.writer().unwrap();
        assert!(w.record_passkey_use(b"a", 3, 4, true, 9).unwrap());
        assert!(!w.record_passkey_use(b"a", 3, 5, true, 9).unwrap());
        drop(w);
        let a = c.reader().unwrap().passkey(b"a").unwrap().unwrap();
        assert_eq!(
            (a.sign_count, a.backed_up, a.last_used_at),
            (4, true, Some(9))
        );
        // Renaming and removing one's own only.
        let mut w = c.writer().unwrap();
        assert!(!w.rename_passkey(ada, b"a", "x").unwrap());
        assert!(w.rename_passkey(ann, b"a", "Phone").unwrap());
        assert!(matches!(
            w.remove_own_passkey(&Actor::user(ada), ann, b"a", 10),
            Err(Error::Forbidden(_))
        ));
        assert!(w.remove_own_passkey(&me, ann, b"a", 10).unwrap());
        assert!(!w.remove_own_passkey(&me, ann, b"a", 10).unwrap());
        // Administrators remove a user's; not the super administrator's,
        // which only they themselves or the host may.
        assert!(matches!(
            w.remove_user_passkeys(&Actor::user(ann), ada, 11),
            Err(Error::Forbidden(_))
        ));
        assert_eq!(
            w.remove_user_passkeys(&Actor::user(ada), ann, 11).unwrap(),
            1
        );
        w.ensure_webauthn_user_handle(root, &[9; 32]).unwrap();
        w.add_passkey(&Actor::user(root), root, &key(b"r", "nas.example"), 20, 12)
            .unwrap()
            .unwrap();
        assert!(matches!(
            w.remove_user_passkeys(&Actor::user(ada), root, 13),
            Err(Error::Forbidden(_))
        ));
        assert_eq!(
            w.remove_user_passkeys(&Actor::user(root), root, 13)
                .unwrap(),
            1
        );
        assert!(matches!(
            w.remove_user_passkeys(&Actor::system(), UserId::new(999), 13),
            Err(Error::NotFound(_))
        ));
        drop(w);
        let actions: Vec<String> = c
            .reader()
            .unwrap()
            .audit_log(&crate::AuditFilter {
                limit: 50,
                ..Default::default()
            })
            .unwrap()
            .into_iter()
            .map(|e| e.action)
            .collect();
        assert!(actions.contains(&"passkey.add".to_owned()));
        assert!(actions.contains(&"passkey.remove".to_owned()));
        assert!(actions.contains(&"passkey.remove_all".to_owned()));
    }
}
