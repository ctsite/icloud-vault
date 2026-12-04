//! The super administrator signing in as another user.
//!
//! The identity hangs on the super administrator's own web session
//! (`user_sessions.acting_as`, `acting_since`, `acting_seen_at`): while set,
//! the session's [`Viewer`](crate::Viewer) is the person's, and so are the
//! permissions every check sees ([`Actor::signed_in_by`]). Each stretch is
//! written to the audit log twice, when it begins and when it ends, with
//! the reason it ended. The catalog ends it by itself, in the same
//! transaction, when the session is signed out or removed, when the person
//! is disabled or deleted, and when the super administrator role moves on;
//! the server ends it when it goes idle or the session expires.

use rusqlite::{Connection, OptionalExtension, Params, params};
use serde_json::json;

use crate::audit::{self, Actor, AuditEntry};
use crate::db::{Reader, Writer};
use crate::error::{Error, Result};
use crate::ids::{SessionId, UserId};
use crate::model::Role;
use crate::scope::session_row;

/// Why signing in as someone ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActingEnd {
    /// The super administrator went back to their own account.
    Stopped,
    /// Nothing was done for this many minutes.
    Idle { minutes: i64 },
    /// The session was signed out (or removed: a new sign-in in the same
    /// browser, a new password, too many sessions).
    SignedOut,
    /// The session expired.
    SessionExpired,
    /// The super administrator role moved to someone else.
    RoleTransferred,
    /// The person was disabled.
    UserDisabled,
    /// The person was deleted.
    UserDeleted,
}

impl ActingEnd {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Idle { .. } => "idle",
            Self::SignedOut => "signed_out",
            Self::SessionExpired => "session_expired",
            Self::RoleTransferred => "role_transferred",
            Self::UserDisabled => "user_disabled",
            Self::UserDeleted => "user_deleted",
        }
    }
}

/// The audit action of the beginning.
pub const START_ACTION: &str = "auth.impersonation_start";
/// The audit action of the end (its detail has the `reason`).
pub const END_ACTION: &str = "auth.impersonation_end";

/// Writes the end of one stretch (the session's user signed in as
/// `acting_as` since `since`).
fn record_end(
    conn: &Connection,
    by: UserId,
    acting_as: Option<UserId>,
    since: i64,
    reason: ActingEnd,
    ip: Option<&str>,
    now: i64,
) -> Result<()> {
    let mut actor = Actor::user(by);
    actor.ip = ip.map(str::to_owned);
    let mut detail = json!({ "reason": reason.as_str(), "since": since });
    if let ActingEnd::Idle { minutes } = reason {
        detail["minutes"] = json!(minutes);
    }
    let mut entry = AuditEntry::new(END_ACTION).detail(detail);
    if let Some(u) = acting_as {
        entry = entry.target("user", u.get());
    }
    audit::record(conn, &actor, &entry, now)?;
    Ok(())
}

/// Ends every stretch of the sessions that `condition` (a condition on
/// `user_sessions`, with `args`) selects, with an audit entry each, and
/// clears it (with the hidden area's opening). Returns how many ended.
/// Called before such sessions are deleted, and when the person or the
/// role goes away.
pub(crate) fn end_where(
    conn: &Connection,
    condition: &str,
    args: impl Params,
    reason: ActingEnd,
    now: i64,
) -> Result<usize> {
    let sql = format!(
        "SELECT id, user_id, acting_as, acting_since FROM user_sessions
         WHERE acting_since IS NOT NULL AND ({condition})"
    );
    let rows: Vec<(SessionId, UserId, Option<UserId>, i64)> = conn
        .prepare(&sql)?
        .query_map(args, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, by, acting_as, since) in &rows {
        record_end(conn, *by, *acting_as, *since, reason, None, now)?;
        clear(conn, *id, *acting_as, reason)?;
    }
    Ok(rows.len())
}

/// Clears a session's stretch, keeping whom it was as and why it ended.
fn clear(
    conn: &Connection,
    session: SessionId,
    acting_as: Option<UserId>,
    reason: ActingEnd,
) -> Result<()> {
    conn.execute(
        "UPDATE user_sessions SET acting_as = NULL, acting_since = NULL, acting_seen_at = NULL,
                                  elevated_until = NULL, acting_ended_as = ?2,
                                  acting_end_reason = ?3
         WHERE id = ?1",
        params![session, acting_as, reason.as_str()],
    )?;
    Ok(())
}

impl Reader<'_> {
    /// Whether a session acts as someone with no activity since
    /// `seen_before`.
    pub fn idle_acting(&self, seen_before: i64) -> Result<bool> {
        self.snapshot(|c| {
            Ok(c.prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM user_sessions WHERE acting_since IS NOT NULL
                                  AND coalesce(acting_seen_at, acting_since) < ?1)",
            )?
            .query_row([seen_before], |r| r.get(0))?)
        })
    }
}

impl Writer<'_> {
    /// The super administrator (`actor`, from their own session `session`)
    /// begins to act as `user`: the session's identity becomes the
    /// person's, the hidden area closes, and the audit log says so.
    ///
    /// Refused: an actor who is not the enabled super administrator, or not
    /// the session's user (`Forbidden`); a session that waits for its
    /// second factor or already acts as someone (`Conflict`); the actor
    /// themself (`Invalid`); a user who does not exist (`NotFound`) or is
    /// disabled (`Conflict`).
    pub fn start_acting(
        &mut self,
        actor: &Actor,
        session: SessionId,
        user: UserId,
        now: i64,
    ) -> Result<()> {
        let tx = self.tx()?;
        let by = actor
            .user
            .filter(|_| actor.token.is_none() && actor.impersonator.is_none())
            .ok_or(Error::Forbidden("only the super administrator may do this"))?;
        if audit::role_of(&tx, by)? != Some(Role::SuperAdmin) {
            return Err(Error::Forbidden("only the super administrator may do this"));
        }
        let s = session_row(&tx, session)?.ok_or(Error::NotFound("session"))?;
        if s.user_id != by {
            return Err(Error::Forbidden("not the caller's session"));
        }
        if s.mfa_pending {
            return Err(Error::Conflict(
                "the session waits for its second factor".into(),
            ));
        }
        if s.acting_since.is_some() {
            return Err(Error::Conflict(
                "the session already acts as someone; stop that first".into(),
            ));
        }
        if user == by {
            return Err(Error::Invalid("one cannot sign in as oneself".into()));
        }
        let disabled: Option<Option<i64>> = tx
            .prepare_cached("SELECT disabled_at FROM users WHERE id = ?1")?
            .query_row([user], |r| r.get(0))
            .optional()?;
        match disabled {
            None => return Err(Error::NotFound("user")),
            Some(Some(_)) => return Err(Error::Conflict("the user is disabled".into())),
            Some(None) => {}
        }
        tx.execute(
            "UPDATE user_sessions SET acting_as = ?2, acting_since = ?3, acting_seen_at = ?3,
                                      elevated_until = NULL, last_seen_at = ?3
             WHERE id = ?1",
            params![session, user, now],
        )?;
        let mut real = Actor::user(by);
        real.ip = actor.ip.clone();
        audit::record(
            &tx,
            &real,
            &AuditEntry::new(START_ACTION).target("user", user.get()),
            now,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Ends the stretch of `session` that began at `since`, if it still
    /// goes on: clears it (and the hidden area's opening) and writes the
    /// end with `reason`. Returns whether this call ended it: false when
    /// there was nothing (left) to end, so concurrent requests write one
    /// entry.
    pub fn end_acting(
        &mut self,
        session: SessionId,
        since: i64,
        reason: ActingEnd,
        ip: Option<&str>,
        now: i64,
    ) -> Result<bool> {
        let tx = self.tx()?;
        let row: Option<(UserId, Option<UserId>)> = tx
            .prepare_cached(
                "SELECT user_id, acting_as FROM user_sessions WHERE id = ?1 AND acting_since = ?2",
            )?
            .query_row(params![session, since], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((by, acting_as)) = row else {
            return Ok(false);
        };
        record_end(&tx, by, acting_as, since, reason, ip, now)?;
        clear(&tx, session, acting_as, reason)?;
        tx.commit()?;
        Ok(true)
    }

    /// Notes on a new session that the browser's previous one acted as
    /// `user` until a new sign-in left it, so a page still made for that
    /// person can be told why it ended (`signed_out`).
    pub fn note_left_acting(&mut self, session: SessionId, user: UserId) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE user_sessions SET acting_ended_as = ?2, acting_end_reason = ?3
             WHERE id = ?1",
            params![session, user, ActingEnd::SignedOut.as_str()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Records activity while acting (for the idle limit), for the stretch
    /// that began at `since` only.
    pub fn touch_acting(&mut self, session: SessionId, since: i64, now: i64) -> Result<()> {
        let tx = self.tx()?;
        tx.execute(
            "UPDATE user_sessions SET acting_seen_at = max(coalesce(acting_seen_at, 0), ?3)
             WHERE id = ?1 AND acting_since = ?2",
            params![session, since, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Ends every stretch with no activity since `seen_before` (idle for
    /// `minutes`). Returns how many ended.
    pub fn end_idle_acting(&mut self, seen_before: i64, minutes: i64, now: i64) -> Result<usize> {
        let tx = self.tx()?;
        let n = end_where(
            &tx,
            "coalesce(acting_seen_at, acting_since) < ?1",
            [seen_before],
            ActingEnd::Idle { minutes },
            now,
        )?;
        tx.commit()?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuditFilter, Catalog, NewUser};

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
                0,
            )
            .unwrap()
    }

    /// Sessions in the tests last until then (the reads judge expiry by
    /// the real clock).
    const FAR: i64 = i64::MAX / 4;

    fn session(c: &Catalog, user: UserId, token: u8) -> SessionId {
        c.writer()
            .unwrap()
            .create_session(user, &[token; 32], false, FAR, None, None, 0)
            .unwrap()
    }

    fn ends(c: &Catalog) -> Vec<(String, Option<i64>, String)> {
        let mut rows: Vec<_> = c
            .reader()
            .unwrap()
            .audit_log(&AuditFilter {
                limit: 100,
                ..AuditFilter::default()
            })
            .unwrap()
            .into_iter()
            .filter(|r| r.action == END_ACTION)
            .map(|r| {
                (
                    r.actor_name.unwrap_or_default(),
                    r.target_id,
                    r.detail["reason"].as_str().unwrap_or("").to_owned(),
                )
            })
            .collect();
        rows.reverse();
        rows
    }

    struct World {
        c: Catalog,
        root: UserId,
        ann: UserId,
        ada: UserId,
        sid: SessionId,
    }

    fn world() -> World {
        let c = Catalog::open_in_memory().unwrap();
        let root = user(&c, "root", Role::SuperAdmin);
        let ann = user(&c, "ann", Role::User);
        let ada = user(&c, "ada", Role::Admin);
        let sid = session(&c, root, 1);
        World {
            c,
            root,
            ann,
            ada,
            sid,
        }
    }

    fn start(w: &World, user: UserId, now: i64) -> Result<()> {
        w.c.writer().unwrap().start_acting(
            &Actor::user(w.root).with_ip("192.0.2.1"),
            w.sid,
            user,
            now,
        )
    }

    #[test]
    fn only_the_super_administrator_starts_and_only_once() {
        let w = world();
        let ada_sid = session(&w.c, w.ada, 2);
        let refused =
            w.c.writer()
                .unwrap()
                .start_acting(&Actor::user(w.ada), ada_sid, w.ann, 1);
        assert!(matches!(refused, Err(Error::Forbidden(_))));
        // Not someone else's session.
        let refused =
            w.c.writer()
                .unwrap()
                .start_acting(&Actor::user(w.root), ada_sid, w.ann, 1);
        assert!(matches!(refused, Err(Error::Forbidden(_))));
        // Not while acting already (the actor is the person then).
        let refused = w.c.writer().unwrap().start_acting(
            &Actor::user(w.ann).signed_in_by(w.root),
            w.sid,
            w.ada,
            1,
        );
        assert!(matches!(refused, Err(Error::Forbidden(_))));
        assert!(matches!(start(&w, w.root, 1), Err(Error::Invalid(_))));
        assert!(matches!(
            start(&w, UserId::new(999), 1),
            Err(Error::NotFound(_))
        ));
        w.c.writer()
            .unwrap()
            .set_user_disabled(&Actor::system(), w.ada, true, 1)
            .unwrap();
        assert!(matches!(start(&w, w.ada, 1), Err(Error::Conflict(_))));
        start(&w, w.ann, 5).unwrap();
        assert!(matches!(start(&w, w.ann, 6), Err(Error::Conflict(_))));
        let s = w.c.reader().unwrap().sessions(w.root).unwrap();
        assert_eq!(s[0].acting(), Some((w.ann, 5)));
        assert_eq!(s[0].acting_seen_at, Some(5));
    }

    #[test]
    fn the_viewer_follows_the_identity() {
        let w = world();
        w.c.writer()
            .unwrap()
            .elevate_session(w.sid, FAR, 1)
            .unwrap();
        let r = w.c.reader().unwrap();
        let (own, _) = r.viewer_for_session(&[1; 32]).unwrap().unwrap();
        assert_eq!(own.user(), Some(w.root));
        drop(r);
        start(&w, w.ann, 10).unwrap();
        let r = w.c.reader().unwrap();
        let (as_ann, s) = r.viewer_for_session(&[1; 32]).unwrap().unwrap();
        assert_eq!(as_ann.user(), Some(w.ann));
        assert_eq!(as_ann.acting_since(), Some(10));
        // Starting closed the hidden area.
        assert_eq!(s.elevated_until, None);
        assert!(!r.may_see_hidden(&as_ann).unwrap());
        // The super administrator's own viewer of this session reads
        // nothing meanwhile.
        assert!(matches!(
            r.visible_accounts(&own),
            Err(Error::Unauthenticated)
        ));
        assert!(r.visible_accounts(&as_ann).is_ok());
        drop(r);
        let ended =
            w.c.writer()
                .unwrap()
                .end_acting(w.sid, 10, ActingEnd::Stopped, Some("192.0.2.1"), 20)
                .unwrap();
        assert!(ended);
        // Once ended, nothing more to end.
        assert!(
            !w.c.writer()
                .unwrap()
                .end_acting(w.sid, 10, ActingEnd::Stopped, None, 21)
                .unwrap()
        );
        let r = w.c.reader().unwrap();
        assert!(matches!(
            r.visible_accounts(&as_ann),
            Err(Error::Unauthenticated)
        ));
        assert!(r.visible_accounts(&own).is_ok());
        // The session keeps whom it was as and why it ended.
        let s = &r.sessions(w.root).unwrap()[0];
        assert_eq!(s.acting(), None);
        assert_eq!(
            (s.acting_ended_as, s.acting_end_reason.as_deref()),
            (Some(w.ann), Some("stopped"))
        );
        drop(r);
        // A later stretch as the same person is another identity.
        start(&w, w.ann, 30).unwrap();
        let r = w.c.reader().unwrap();
        assert!(matches!(
            r.visible_accounts(&as_ann),
            Err(Error::Unauthenticated)
        ));
        drop(r);
        assert_eq!(
            ends(&w.c),
            [("root".into(), Some(w.ann.get()), "stopped".into())]
        );
    }

    #[test]
    fn audit_entries_name_both_people() {
        let w = world();
        start(&w, w.ann, 10).unwrap();
        w.c.writer()
            .unwrap()
            .record_audit(
                &Actor::user(w.ann).with_ip("192.0.2.1").signed_in_by(w.root),
                &AuditEntry::new("account.update"),
                11,
            )
            .unwrap();
        let r = w.c.reader().unwrap();
        let all = r
            .audit_log(&AuditFilter {
                limit: 10,
                ..AuditFilter::default()
            })
            .unwrap();
        let e = &all[0];
        assert_eq!(e.action, "account.update");
        assert_eq!(e.actor_user, Some(w.root));
        assert_eq!(e.actor_name.as_deref(), Some("root"));
        assert_eq!(e.acting_as_user, Some(w.ann));
        assert_eq!(e.acting_as_name.as_deref(), Some("ann"));
        let start = &all[1];
        assert_eq!(start.action, START_ACTION);
        assert_eq!(start.actor_user, Some(w.root));
        assert_eq!(start.acting_as_user, None);
        assert_eq!(start.target_id, Some(w.ann.get()));
        assert_eq!(start.ip.as_deref(), Some("192.0.2.1"));
        let as_ann = r
            .audit_log(&AuditFilter {
                acting_as: Some(w.ann),
                limit: 10,
                ..AuditFilter::default()
            })
            .unwrap();
        assert_eq!(as_ann.len(), 1);
        assert_eq!(as_ann[0].action, "account.update");
    }

    #[test]
    fn it_ends_when_the_person_or_the_role_goes_or_the_session_does() {
        // Disabled.
        let w = world();
        start(&w, w.ann, 10).unwrap();
        w.c.writer()
            .unwrap()
            .set_user_disabled(&Actor::user(w.ada), w.ann, true, 20)
            .unwrap();
        assert_eq!(
            ends(&w.c),
            [("root".into(), Some(w.ann.get()), "user_disabled".into())]
        );
        assert_eq!(
            w.c.reader().unwrap().sessions(w.root).unwrap()[0].acting(),
            None
        );

        // Deleted: the entry still names them.
        let w = world();
        start(&w, w.ann, 10).unwrap();
        w.c.writer()
            .unwrap()
            .delete_user(&Actor::user(w.ada), w.ann, 20)
            .unwrap();
        let log =
            w.c.reader()
                .unwrap()
                .audit_log(&AuditFilter {
                    limit: 10,
                    ..AuditFilter::default()
                })
                .unwrap();
        let end = log.iter().find(|r| r.action == END_ACTION).unwrap();
        assert_eq!(end.detail["reason"], "user_deleted");
        assert_eq!(end.detail["targetName"], "ann");
        assert_eq!(
            w.c.reader().unwrap().sessions(w.root).unwrap()[0].acting(),
            None
        );

        // The role moved on.
        let w = world();
        start(&w, w.ann, 10).unwrap();
        w.c.writer()
            .unwrap()
            .transfer_super_admin(&Actor::system(), w.ada, 20)
            .unwrap();
        assert_eq!(
            ends(&w.c),
            [("root".into(), Some(w.ann.get()), "role_transferred".into())]
        );

        // Signed out, one way or another.
        let w = world();
        start(&w, w.ann, 10).unwrap();
        w.c.writer().unwrap().delete_session(w.sid).unwrap();
        assert_eq!(
            ends(&w.c),
            [("root".into(), Some(w.ann.get()), "signed_out".into())]
        );
        let w = world();
        start(&w, w.ann, 10).unwrap();
        w.c.writer()
            .unwrap()
            .delete_user_sessions(w.root, None)
            .unwrap();
        assert_eq!(ends(&w.c).len(), 1);
        let w = world();
        start(&w, w.ann, 10).unwrap();
        assert!(
            w.c.writer()
                .unwrap()
                .delete_user_session(w.root, w.sid)
                .unwrap()
        );
        assert_eq!(ends(&w.c).len(), 1);
        let w = world();
        start(&w, w.ann, 10).unwrap();
        let newer = session(&w.c, w.root, 3);
        w.c.writer().unwrap().touch_session(newer, FAR, 50).unwrap();
        w.c.writer().unwrap().trim_user_sessions(w.root, 1).unwrap();
        assert_eq!(ends(&w.c).len(), 1);

        // Expired and pruned.
        let w = world();
        start(&w, w.ann, 10).unwrap();
        w.c.writer().unwrap().prune_sessions(FAR).unwrap();
        assert_eq!(
            ends(&w.c),
            [("root".into(), Some(w.ann.get()), "session_expired".into())]
        );
    }

    #[test]
    fn idle_stretches_end_and_activity_keeps_them() {
        let w = world();
        start(&w, w.ann, 10).unwrap();
        w.c.writer().unwrap().touch_acting(w.sid, 10, 500).unwrap();
        // A touch of another stretch does nothing.
        w.c.writer().unwrap().touch_acting(w.sid, 11, 900).unwrap();
        assert_eq!(
            w.c.writer()
                .unwrap()
                .end_idle_acting(400, 60, 1000)
                .unwrap(),
            0
        );
        assert_eq!(
            w.c.writer()
                .unwrap()
                .end_idle_acting(501, 60, 1000)
                .unwrap(),
            1
        );
        let log =
            w.c.reader()
                .unwrap()
                .audit_log(&AuditFilter {
                    limit: 10,
                    ..AuditFilter::default()
                })
                .unwrap();
        assert_eq!(log[0].detail["reason"], "idle");
        assert_eq!(log[0].detail["minutes"], 60);
    }
}
