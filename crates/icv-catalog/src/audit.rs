//! The audit log: administrative actions and sensitive access.

use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{Reader, Writer};
use crate::error::Result;
use crate::ids::{AccountId, AuditId, TokenId, UserId};
use crate::model::Role;
use crate::sql::parse_json;

/// Who did something. Written into the audit log; for users, also checked
/// against what they are allowed to do.
///
/// While the super administrator is signed in as someone else, `user` is
/// that person (whose permissions every check sees) and `impersonator` the
/// super administrator. The log then names the super administrator as the
/// actor and the person as who it was done as.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Actor {
    pub user: Option<UserId>,
    pub token: Option<TokenId>,
    /// The client's address, as the server saw it.
    pub ip: Option<String>,
    /// The super administrator signed in as `user`.
    pub impersonator: Option<UserId>,
}

impl Actor {
    /// The service itself or its command line, run by whoever controls the
    /// host (first-time setup, `user reset-password`). Passes every
    /// permission check of the catalog.
    pub fn system() -> Self {
        Self::default()
    }

    pub fn user(user: UserId) -> Self {
        Self {
            user: Some(user),
            ..Self::default()
        }
    }

    pub fn token(token: TokenId) -> Self {
        Self {
            token: Some(token),
            ..Self::default()
        }
    }

    pub fn with_ip(mut self, ip: impl Into<String>) -> Self {
        self.ip = Some(ip.into());
        self
    }

    /// The same actor, done by `by` signed in as the actor's user.
    pub fn signed_in_by(mut self, by: UserId) -> Self {
        self.impersonator = Some(by);
        self
    }

    pub(crate) fn is_system(&self) -> bool {
        self.user.is_none() && self.token.is_none()
    }
}

/// One entry to write.
#[derive(Debug, Clone)]
pub struct AuditEntry<'a> {
    pub action: &'a str,
    pub target_type: Option<&'a str>,
    pub target_id: Option<i64>,
    pub account: Option<AccountId>,
    pub detail: Value,
}

impl<'a> AuditEntry<'a> {
    pub fn new(action: &'a str) -> Self {
        Self {
            action,
            target_type: None,
            target_id: None,
            account: None,
            detail: Value::Object(Default::default()),
        }
    }

    pub fn target(mut self, kind: &'a str, id: i64) -> Self {
        self.target_type = Some(kind);
        self.target_id = Some(id);
        self
    }

    pub fn account(mut self, account: AccountId) -> Self {
        self.account = Some(account);
        self
    }

    pub fn detail(mut self, detail: Value) -> Self {
        self.detail = detail;
        self
    }
}

/// A stored entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditRecord {
    pub id: AuditId,
    pub at: i64,
    /// Who did it: the user (the super administrator, when signed in as
    /// someone else) or the token.
    pub actor_user: Option<UserId>,
    pub actor_token: Option<TokenId>,
    pub actor_name: Option<String>,
    /// The user it was done as, when the super administrator was signed in
    /// as them; their user name then.
    pub acting_as_user: Option<UserId>,
    pub acting_as_name: Option<String>,
    pub action: String,
    pub target_type: Option<String>,
    pub target_id: Option<i64>,
    pub account: Option<AccountId>,
    pub ip: Option<String>,
    pub detail: Value,
}

/// An action an audit listing keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditAction {
    /// This action, for example `user.create`.
    Exact(String),
    /// The actions named after this group and a dot: `Group("auth")`
    /// keeps `auth.sign_in` and `auth.locked`, not `authx.y`.
    Group(String),
}

impl AuditAction {
    /// At most this many actions in one listing.
    pub const MAX_LIST: usize = 50;

    /// The API's form of a list: actions separated by commas, each exact
    /// (`user.create`) or a group ending in `.*` (`auth.*`), for example
    /// `token.*,integration.*`. `None` when an item is empty, when a `*`
    /// stands anywhere but in such an end, or when there are more than
    /// [`Self::MAX_LIST`].
    pub fn parse_list(text: &str) -> Option<Vec<Self>> {
        let mut list = Vec::new();
        for item in text.split(',') {
            let item = item.trim();
            let action = match item.strip_suffix(".*") {
                Some(group) => Self::Group(group.to_owned()),
                None => Self::Exact(item.to_owned()),
            };
            let (Self::Exact(name) | Self::Group(name)) = &action;
            if name.is_empty() || name.contains('*') {
                return None;
            }
            list.push(action);
        }
        (list.len() <= Self::MAX_LIST).then_some(list)
    }
}

/// Which entries to list, newest first.
#[derive(Debug, Clone, Default)]
pub struct AuditFilter<'a> {
    pub account: Option<AccountId>,
    /// Only entries with one of these actions; all when empty.
    pub actions: &'a [AuditAction],
    pub actor: Option<UserId>,
    /// Only entries done while signed in as this user.
    pub acting_as: Option<UserId>,
    /// Only entries this user did, that were done as them (`acting_as`),
    /// and where signing in as them began and ended.
    pub person: Option<UserId>,
    /// Only entries of signing in as someone (`true`: those done while
    /// signed in as someone, and the start and end of each stretch), or
    /// only the others (`false`).
    pub acting: Option<bool>,
    /// Only entries written at or after this time.
    pub since: Option<i64>,
    /// Entries older than this one (keyset).
    pub before: Option<AuditId>,
    pub limit: usize,
}

pub(crate) fn record(
    conn: &Connection,
    actor: &Actor,
    entry: &AuditEntry<'_>,
    now: i64,
) -> Result<AuditId> {
    let username = |u: UserId| -> Result<Option<String>> {
        Ok(conn
            .prepare_cached("SELECT username FROM users WHERE id = ?1")?
            .query_row([u], |r| r.get(0))
            .optional()?)
    };
    // Signed in as someone: the super administrator did it, as `user`.
    let (actor_user, acting_as) = match (actor.impersonator, actor.user) {
        (Some(by), Some(user)) => (Some(by), Some(user)),
        (_, user) => (user, None),
    };
    let acting_as_name = match acting_as {
        Some(u) => username(u)?,
        None => None,
    };
    let name: Option<String> = match (actor_user, actor.token) {
        (Some(u), _) => username(u)?,
        (None, Some(t)) => conn
            .prepare_cached("SELECT 'token:' || name FROM api_tokens WHERE id = ?1")?
            .query_row([t], |r| r.get(0))
            .optional()?,
        (None, None) => Some("system".to_owned()),
    };
    // The target's name as it is now, so the entry stays readable after
    // the user, account or channel is gone.
    let target_name: Option<String> = match (entry.target_type, entry.target_id) {
        (Some("user"), Some(id)) => conn
            .prepare_cached("SELECT username FROM users WHERE id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?,
        (Some("account"), Some(id)) => conn
            .prepare_cached("SELECT display_name FROM accounts WHERE id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?,
        (Some("channel"), Some(id)) => conn
            .prepare_cached("SELECT name FROM notification_channels WHERE id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?,
        _ => None,
    };
    let mut detail = entry.detail.clone();
    if let Some(n) = target_name {
        match &mut detail {
            Value::Object(o) => {
                o.entry("targetName").or_insert(Value::String(n));
            }
            Value::Null => detail = serde_json::json!({ "targetName": n }),
            _ => {}
        }
    }
    conn.prepare_cached(
        "INSERT INTO audit_log (at, actor_user_id, actor_token_id, actor_name, action,
                                target_type, target_id, account_id, ip, detail,
                                acting_as_user_id, acting_as_name)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?
    .execute(params![
        now,
        actor_user,
        actor.token,
        name,
        entry.action,
        entry.target_type,
        entry.target_id,
        entry.account,
        actor.ip,
        detail.to_string(),
        acting_as,
        acting_as_name,
    ])?;
    Ok(AuditId::new(conn.last_insert_rowid()))
}

/// Errors unless the actor is the system or an enabled administrator.
pub(crate) fn require_admin(conn: &Connection, actor: &Actor) -> Result<()> {
    if actor.is_system() {
        return Ok(());
    }
    let Some(user) = actor.user else {
        return Err(crate::Error::Forbidden("only administrators may do this"));
    };
    if role_of(conn, user)?.is_some_and(Role::is_admin) {
        Ok(())
    } else {
        Err(crate::Error::Forbidden("only administrators may do this"))
    }
}

/// Errors unless the actor is the system or `user` themselves. Guards
/// what would let someone take over the super administrator.
pub(crate) fn require_self_or_system(actor: &Actor, user: UserId) -> Result<()> {
    if actor.is_system() || actor.user == Some(user) {
        Ok(())
    } else {
        Err(crate::Error::Forbidden(
            "only the super administrator may do this to their own user",
        ))
    }
}

/// The super administrator, if set up (enabled or not).
pub(crate) fn super_admin(conn: &Connection) -> Result<Option<UserId>> {
    Ok(conn
        .prepare_cached("SELECT id FROM users WHERE role = 'super_admin'")?
        .query_row([], |r| r.get(0))
        .optional()?)
}

/// The role of an enabled user.
pub(crate) fn role_of(conn: &Connection, user: UserId) -> Result<Option<Role>> {
    let role: Option<String> = conn
        .prepare_cached("SELECT role FROM users WHERE id = ?1 AND disabled_at IS NULL")?
        .query_row([user], |r| r.get(0))
        .optional()?;
    role.map(|r| Role::parse(&r)).transpose()
}

impl Writer<'_> {
    /// Writes an entry the catalog does not write by itself, for example a
    /// sign-in or a failed one.
    pub fn record_audit(
        &mut self,
        actor: &Actor,
        entry: &AuditEntry<'_>,
        now: i64,
    ) -> Result<AuditId> {
        let tx = self.tx()?;
        let id = record(&tx, actor, entry, now)?;
        tx.commit()?;
        Ok(id)
    }

    /// Deletes entries older than `before`; returns how many.
    pub fn prune_audit_log(&mut self, before: i64) -> Result<usize> {
        let tx = self.tx()?;
        let n = tx.execute("DELETE FROM audit_log WHERE at < ?1", [before])?;
        tx.commit()?;
        Ok(n)
    }
}

impl Reader<'_> {
    /// The audit log, newest first. For administrators; the server checks
    /// the role.
    pub fn audit_log(&self, filter: &AuditFilter<'_>) -> Result<Vec<AuditRecord>> {
        let (sql, args) = audit_query(filter);
        self.snapshot(|c| {
            let mut stmt = c.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(args), |r| {
                let detail: Option<String> = r.get(10)?;
                Ok(AuditRecord {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    actor_user: r.get(2)?,
                    actor_token: r.get(3)?,
                    actor_name: r.get(4)?,
                    acting_as_user: r.get(11)?,
                    acting_as_name: r.get(12)?,
                    action: r.get(5)?,
                    target_type: r.get(6)?,
                    target_id: r.get(7)?,
                    account: r.get(8)?,
                    ip: r.get(9)?,
                    detail: parse_json(detail.as_deref()),
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}

/// The listing's statement and its arguments. It walks the entries newest
/// first by id and stops at the page's end, whatever the filter.
fn audit_query(filter: &AuditFilter<'_>) -> (String, Vec<Sql>) {
    let mut sql = String::from(
        "SELECT id, at, actor_user_id, actor_token_id, actor_name, action, target_type,
                target_id, account_id, ip, detail, acting_as_user_id, acting_as_name
         FROM audit_log
         WHERE (?1 IS NULL OR account_id = ?1)
           AND (?2 IS NULL OR actor_user_id = ?2)
           AND (?3 IS NULL OR id < ?3)
           AND (?4 IS NULL OR at >= ?4)
           AND (?6 IS NULL OR acting_as_user_id = ?6)
           AND (?7 IS NULL OR actor_user_id = ?7 OR acting_as_user_id = ?7
                OR (+action IN ('auth.impersonation_start', 'auth.impersonation_end')
                    AND target_type = 'user' AND target_id = ?7))
           AND (?8 IS NULL OR (acting_as_name IS NOT NULL
                               OR +action IN ('auth.impersonation_start',
                                              'auth.impersonation_end')) = ?8)",
    );
    let mut args: Vec<Sql> = vec![
        filter.account.map(|a| a.get()).into(),
        filter.actor.map(|u| u.get()).into(),
        filter.before.map(|b| b.get()).into(),
        filter.since.into(),
        limit(filter.limit).into(),
        filter.acting_as.map(|u| u.get()).into(),
        filter.person.map(|u| u.get()).into(),
        filter.acting.into(),
    ];
    // `+action` keeps the planner off the action index, which would gather
    // every match and sort it by id before taking a page.
    let mut any = Vec::new();
    for action in filter.actions {
        match action {
            AuditAction::Exact(name) => {
                args.push(name.clone().into());
                any.push(format!("+action = ?{}", args.len()));
            }
            // In the column's binary order `/` comes right after `.`, so the
            // range holds exactly the names that begin with `group.`; a `_`
            // or `%` in the name stands for itself.
            AuditAction::Group(name) => {
                args.push(format!("{name}.").into());
                args.push(format!("{name}/").into());
                let to = args.len();
                any.push(format!("(+action >= ?{} AND +action < ?{to})", to - 1));
            }
        }
    }
    if !any.is_empty() {
        sql.push_str(&format!(" AND ({})", any.join(" OR ")));
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?5");
    (sql, args)
}

/// A page size between 1 and 1000 (0 means 100).
pub(crate) fn limit(n: usize) -> i64 {
    let n = if n == 0 { 100 } else { n.min(1000) };
    i64::try_from(n).unwrap_or(100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Catalog;

    fn exact(name: &str) -> AuditAction {
        AuditAction::Exact(name.into())
    }

    fn group(name: &str) -> AuditAction {
        AuditAction::Group(name.into())
    }

    #[test]
    fn lists_of_actions_parse_from_the_api_form() {
        assert_eq!(
            AuditAction::parse_list("user.create"),
            Some(vec![exact("user.create")])
        );
        assert_eq!(
            AuditAction::parse_list("user.*,setup.*"),
            Some(vec![group("user"), group("setup")])
        );
        assert_eq!(
            AuditAction::parse_list("token.*, auth.sign_in"),
            Some(vec![group("token"), exact("auth.sign_in")])
        );
        // A group may itself have dots.
        assert_eq!(AuditAction::parse_list("a.b.*"), Some(vec![group("a.b")]));
        for bad in [
            "",
            ",",
            "auth.*,",
            ",auth.*",
            "auth.*,,user.*",
            " ",
            "*",
            ".*",
            "auth*",
            "auth.**",
            "a.*.b",
            "*.sign_in",
            "auth.sign_*",
        ] {
            assert_eq!(AuditAction::parse_list(bad), None, "{bad:?}");
        }
        let most = vec!["user.*"; AuditAction::MAX_LIST].join(",");
        assert_eq!(
            AuditAction::parse_list(&most).map(|l| l.len()),
            Some(AuditAction::MAX_LIST)
        );
        assert_eq!(AuditAction::parse_list(&format!("{most},auth.*")), None);
    }

    /// The actions of the entries listed, oldest first.
    fn listed(c: &Catalog, filter: AuditFilter<'_>) -> Vec<(String, i64)> {
        let mut rows: Vec<(String, i64)> = c
            .reader()
            .unwrap()
            .audit_log(&AuditFilter {
                limit: 100,
                ..filter
            })
            .unwrap()
            .into_iter()
            .map(|r| (r.action, r.at))
            .collect();
        rows.reverse();
        rows
    }

    fn actions(rows: &[(String, i64)]) -> Vec<&str> {
        rows.iter().map(|(a, _)| a.as_str()).collect()
    }

    #[test]
    fn listings_keep_exact_actions_groups_and_a_time() {
        let c = Catalog::open_in_memory().unwrap();
        let written = [
            ("auth.sign_in", 1_000),
            ("auth.sign_in_failed", 2_000),
            ("authx.y", 3_000),
            ("user_x.create", 4_000),
            ("userax.create", 5_000),
            ("user.create", 6_000),
            ("auth.locked", 7_000),
            ("setup.complete", 8_000),
        ];
        let mut w = c.writer().unwrap();
        let mut ids = Vec::new();
        for (action, at) in written {
            ids.push(
                w.record_audit(&Actor::system(), &AuditEntry::new(action), at)
                    .unwrap(),
            );
        }
        drop(w);
        let all = |list: &[AuditAction]| {
            actions(&listed(
                &c,
                AuditFilter {
                    actions: list,
                    ..AuditFilter::default()
                },
            ))
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
        };

        // Nothing asked: everything.
        assert_eq!(all(&[]).len(), written.len());
        // Exact stays exact: not the actions it begins.
        assert_eq!(all(&[exact("auth.sign_in")]), ["auth.sign_in"]);
        // A group ends at its dot.
        assert_eq!(
            all(&[group("auth")]),
            ["auth.sign_in", "auth.sign_in_failed", "auth.locked"]
        );
        assert!(all(&[group("aut")]).is_empty());
        assert!(all(&[group("auth.sign")]).is_empty());
        assert_eq!(all(&[group("authx")]), ["authx.y"]);
        // `_` is a character like any other, in groups and exact names.
        assert_eq!(all(&[group("user_x")]), ["user_x.create"]);
        assert_eq!(all(&[exact("user_x.create")]), ["user_x.create"]);
        assert!(all(&[group("user%")]).is_empty());
        // Several: any of them, still newest first.
        assert_eq!(
            all(&[group("user"), group("setup")]),
            ["user.create", "setup.complete"]
        );
        assert_eq!(
            all(&[exact("authx.y"), group("user_x"), exact("auth.locked")]),
            ["authx.y", "user_x.create", "auth.locked"]
        );

        // `since` keeps what was written at that moment and after.
        let since = |at: i64, list: &[AuditAction], before: Option<AuditId>| {
            listed(
                &c,
                AuditFilter {
                    actions: list,
                    since: Some(at),
                    before,
                    ..AuditFilter::default()
                },
            )
        };
        let rows = since(6_000, &[], None);
        assert_eq!(
            actions(&rows),
            ["user.create", "auth.locked", "setup.complete"]
        );
        assert!(rows.iter().all(|(_, at)| *at >= 6_000));
        assert_eq!(since(6_001, &[], None).len(), 2);
        assert!(since(8_001, &[], None).is_empty());
        assert_eq!(
            actions(&since(2_000, &[group("auth")], None)),
            ["auth.sign_in_failed", "auth.locked"]
        );
        // With `before`: the older page within the time and the group.
        assert_eq!(
            actions(&since(2_000, &[group("auth")], Some(ids[6]))),
            ["auth.sign_in_failed"]
        );
        assert!(since(3_000, &[group("auth")], Some(ids[6])).is_empty());
        // And with a page size: the newest of them.
        let page = c
            .reader()
            .unwrap()
            .audit_log(&AuditFilter {
                actions: &[group("auth"), group("user")],
                since: Some(1_000),
                limit: 2,
                ..AuditFilter::default()
            })
            .unwrap();
        let page: Vec<&str> = page.iter().map(|r| r.action.as_str()).collect();
        assert_eq!(page, ["auth.locked", "user.create"]);
    }

    #[test]
    fn listings_walk_the_ids_newest_first_whatever_the_filter() {
        let c = Catalog::open_in_memory().unwrap();
        let mut w = c.writer().unwrap();
        for i in 0..400 {
            let action = [
                "auth.sign_in",
                "user.create",
                "settings.update",
                "auth.locked",
            ][i % 4];
            w.record_audit(&Actor::system(), &AuditEntry::new(action), i as i64)
                .unwrap();
        }
        drop(w);
        let lists = [
            vec![],
            vec![exact("auth.sign_in")],
            vec![group("auth")],
            vec![group("auth"), group("user"), exact("settings.update")],
        ];
        let r = c.reader().unwrap();
        for analyzed in [false, true] {
            for list in &lists {
                for since in [None, Some(10)] {
                    let filter = AuditFilter {
                        actions: list,
                        since,
                        before: Some(AuditId::new(300)),
                        limit: 50,
                        ..AuditFilter::default()
                    };
                    let (sql, args) = audit_query(&filter);
                    let plan: Vec<String> = r
                        .snapshot(|c| {
                            if analyzed {
                                c.execute_batch("ANALYZE")?;
                            }
                            let mut stmt = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                            let rows = stmt
                                .query_map(params_from_iter(args), |r| r.get::<_, String>(3))?
                                .collect::<rusqlite::Result<_>>()?;
                            Ok(rows)
                        })
                        .unwrap();
                    assert!(
                        plan.iter()
                            .all(|step| !step.contains("TEMP B-TREE") && !step.contains("INDEX")),
                        "{list:?} {since:?} analyzed={analyzed}: {plan:?}"
                    );
                }
            }
        }
    }
}
