//! The event stream (server-sent events) that keeps the website current:
//! notifications, sync progress, account changes. Each user may have a
//! few open; the stream ends when the session does or the server stops.
//!
//! Account events go to those who may see or manage the account (its
//! owner and viewers, the administrators), decided again whenever access
//! changes. Events have ids that keep growing across restarts; a stream
//! that reconnects with `Last-Event-ID` gets the events it missed from a
//! bounded buffer (progress excepted: the current progress of each run
//! is sent instead), or `lagged` when they are no longer kept.

use std::collections::{HashSet, VecDeque};
use std::convert::Infallible;
use std::time::Duration;

use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::Stream;
use http::StatusCode;
use icv_catalog::{AccountId, UserId};
use tokio::sync::broadcast;

use crate::auth::{SignedIn, session_hash};
use crate::error::{ApiError, ApiResult, Problem};
use crate::extract::ApiQuery;
use crate::state::{AppState, Audience, ServerEvent};

/// Where a reconnecting client left off.
#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct StreamQuery {
    /// The last event id seen (when `Last-Event-ID` cannot be sent).
    pub last_event_id: Option<String>,
}

/// Counts an open stream until dropped.
struct StreamGuard {
    state: AppState,
    user: UserId,
}

impl StreamGuard {
    fn acquire(state: &AppState, user: UserId) -> ApiResult<Self> {
        let opts = state.options();
        let mut c = state
            .inner
            .streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mine = c.per_user.get(&user).copied().unwrap_or(0);
        if c.total >= opts.streams_total || mine >= opts.streams_per_user {
            return Err(
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "events.too_many_streams")
                    .retry_after(30),
            );
        }
        c.total += 1;
        *c.per_user.entry(user).or_insert(0) += 1;
        Ok(Self {
            state: state.clone(),
            user,
        })
    }
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        let mut c = self
            .state
            .inner
            .streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        c.total = c.total.saturating_sub(1);
        if let Some(n) = c.per_user.get_mut(&self.user) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.per_user.remove(&self.user);
            }
        }
    }
}

struct Feed {
    _guard: StreamGuard,
    state: AppState,
    user: UserId,
    /// While the super administrator is signed in as `user`: since when.
    /// The stream ends when the session is someone else.
    acting_since: Option<i64>,
    admin: bool,
    hash: Vec<u8>,
    events: broadcast::Receiver<(u64, ServerEvent)>,
    shutdown: tokio::sync::watch::Receiver<bool>,
    check: tokio::time::Interval,
    /// Sent first: `ready`, missed events, progress.
    queued: VecDeque<Event>,
    /// Live events up to this id were sent from the buffer already.
    replayed_to: u64,
    /// The accounts this user may see or manage, and the access
    /// generation they were read at.
    accounts: HashSet<AccountId>,
    /// The accounts whose files this user sees.
    file_accounts: HashSet<AccountId>,
    generation: u64,
}

/// The accounts a user may see or manage (administrators: all), whether
/// they are an administrator now, and the accounts whose files they see.
async fn reach(state: &AppState, user: UserId) -> (bool, HashSet<AccountId>, HashSet<AccountId>) {
    state
        .db(move |c| {
            let r = c.reader()?;
            let admin = r
                .user(user)?
                .is_some_and(|u| u.role.is_admin() && !u.disabled);
            let accounts = if admin {
                r.accounts()?.into_iter().map(|a| a.id).collect()
            } else {
                r.user_grants(user)?
                    .into_iter()
                    .map(|g| g.account)
                    .collect()
            };
            let files = match r.viewer_for_user(user)? {
                Some(v) => r.visible_drive_accounts(&v)?.into_iter().collect(),
                None => HashSet::new(),
            };
            Ok((admin, accounts, files))
        })
        .await
        .unwrap_or_default()
}

/// The files' figures leave a `sync.progress` for those who do not see the
/// account's files.
fn redact_progress(files: &HashSet<AccountId>, event: &str, data: &mut serde_json::Value) {
    if event != "sync.progress" {
        return;
    }
    let account = data["accountId"]
        .as_str()
        .and_then(|a| a.parse::<i64>().ok())
        .map(AccountId::new);
    if account.is_none_or(|a| !files.contains(&a))
        && let Some(p) = data.get_mut("progress").and_then(|p| p.as_object_mut())
    {
        p.insert("files".into(), serde_json::Value::Null);
    }
}

impl Feed {
    fn mine(&self, audience: &Audience) -> bool {
        match audience {
            Audience::User(u) => *u == self.user,
            Audience::Administrators => self.admin,
            Audience::Everyone => true,
            Audience::Account(a) => self.accounts.contains(a),
            Audience::AccountFiles(a) => self.file_accounts.contains(a),
        }
    }

    async fn refresh_reach(&mut self) {
        let g = self
            .state
            .inner
            .access_generation
            .load(std::sync::atomic::Ordering::SeqCst);
        if g != self.generation {
            let (admin, accounts, files) = reach(&self.state, self.user).await;
            self.admin = admin;
            self.accounts = accounts;
            self.file_accounts = files;
            self.generation = g;
        }
    }

    /// Whether the session still is who the stream was opened for (and,
    /// signed in as someone, has not gone idle: that ends here too).
    async fn alive(&self) -> bool {
        let hash = self.hash.clone();
        let found = self
            .state
            .db(move |c| c.reader()?.viewer_for_session(&hash))
            .await
            .ok()
            .flatten();
        let Some((viewer, session)) = found else {
            return false;
        };
        if viewer.user() != Some(self.user) || viewer.acting_since() != self.acting_since {
            return false;
        }
        if let Some(since) = self.acting_since {
            let lifetimes = self.state.options().sessions;
            let idle = i64::try_from(lifetimes.acting_idle.as_millis()).unwrap_or(i64::MAX);
            let seen = session.acting_seen_at.unwrap_or(since);
            if self.state.now_ms().saturating_sub(seen) >= idle {
                let minutes = i64::try_from(lifetimes.acting_idle.as_secs() / 60).unwrap_or(0);
                let _ = crate::auth::end_acting(
                    &self.state,
                    session.id,
                    since,
                    icv_catalog::ActingEnd::Idle { minutes },
                    None,
                )
                .await;
                return false;
            }
        }
        true
    }

    async fn next(&mut self) -> Option<Event> {
        if let Some(e) = self.queued.pop_front() {
            return Some(e);
        }
        loop {
            tokio::select! {
                ev = self.events.recv() => match ev {
                    Ok((id, ev)) => {
                        if id <= self.replayed_to {
                            continue;
                        }
                        if matches!(ev.audience, Audience::Account(_) | Audience::AccountFiles(_)) {
                            self.refresh_reach().await;
                        }
                        if self.mine(&ev.audience) {
                            let mut data = ev.data;
                            redact_progress(&self.file_accounts, &ev.event, &mut data);
                            return Some(
                                Event::default()
                                    .id(id.to_string())
                                    .event(ev.event)
                                    .data(data.to_string()),
                            );
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        // The website reloads what it shows.
                        return Some(Event::default().event("lagged").data(n.to_string()));
                    }
                    Err(broadcast::error::RecvError::Closed) => return None,
                },
                _ = self.shutdown.changed() => return None,
                _ = self.check.tick() => {
                    if !self.alive().await {
                        return None;
                    }
                }
            }
        }
    }
}

/// Opens the event stream (server-sent events). Events have ids and
/// names, with JSON data: `ready` first (`{"userId": "<id>"}`), then (after a reconnect) the
/// events missed meanwhile, the progress of the runs in progress, and
/// then `notification`, `sync.progress`, `sync.finished`,
/// `account.updated` as they happen; comments (`: ping`) keep it open. It
/// ends when the session does. With `Last-Event-ID` (or `?lastEventId=`)
/// missed events are sent again from a bounded buffer; when they are no
/// longer kept (or the id is unknown), `lagged` says to reload.
#[utoipa::path(get, path = "/api/v1/events", tag = "events", params(StreamQuery),
    responses(
        (status = 200, content_type = "text/event-stream", description = "Server-sent events"),
        (status = 401, body = Problem),
        (status = 429, body = Problem, description = "`events.too_many_streams`"),
    ), security(("session" = [])))]
pub async fn open_stream(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    headers: http::HeaderMap,
    ApiQuery(q): ApiQuery<StreamQuery>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    // Counted for the person at the keyboard (signed in as someone, not
    // against that person's streams).
    let guard = StreamGuard::acquire(&state, s.real().id)?;
    let heartbeat = state.options().stream_heartbeat;
    let mut check = tokio::time::interval((heartbeat * 4).max(Duration::from_millis(200)));
    check.reset();
    let sent_id: Option<String> = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or(q.last_event_id);
    let last: Option<u64> = sent_id.as_deref().and_then(|v| v.trim().parse().ok());
    // An id that is not one of ours at all.
    let foreign = sent_id.is_some() && last.is_none();
    // Subscribe before looking at the buffer: nothing falls in between
    // (what is in both is sent once).
    let events = state.inner.events.subscribe();
    let generation = state
        .inner
        .access_generation
        .load(std::sync::atomic::Ordering::SeqCst);
    let (admin, accounts, file_accounts) = reach(&state, s.user.id).await;
    let (latest, evicted, buffered): (u64, u64, Vec<(u64, ServerEvent)>) = {
        let recent = state
            .inner
            .recent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            state
                .inner
                .event_id
                .load(std::sync::atomic::Ordering::SeqCst),
            state
                .inner
                .evicted
                .load(std::sync::atomic::Ordering::SeqCst),
            recent.iter().cloned().collect(),
        )
    };
    let mut feed = Feed {
        _guard: guard,
        user: s.user.id,
        acting_since: s.acting.as_ref().map(|a| a.since),
        admin,
        hash: session_hash(&s.token),
        events,
        shutdown: state.inner.shutdown.clone(),
        check,
        queued: VecDeque::new(),
        replayed_to: 0,
        accounts,
        file_accounts,
        generation,
        state: state.clone(),
    };
    feed.queued.push_back(
        Event::default()
            .id(latest.to_string())
            .event("ready")
            .data(serde_json::json!({ "userId": s.user.id.to_string() }).to_string()),
    );
    if let Some(last) = last.filter(|l| *l < latest) {
        // Nothing after `last` was dropped from the buffer, and `last` is
        // from this run of the server: replay; otherwise reload.
        if last >= evicted && last >= state.inner.first_event_id {
            for (id, ev) in buffered.into_iter().filter(|(id, _)| *id > last) {
                if feed.mine(&ev.audience) {
                    let mut data = ev.data;
                    redact_progress(&feed.file_accounts, &ev.event, &mut data);
                    feed.queued.push_back(
                        Event::default()
                            .id(id.to_string())
                            .event(ev.event)
                            .data(data.to_string()),
                    );
                }
            }
        } else {
            feed.queued.push_back(
                Event::default()
                    .event("lagged")
                    .data(latest.saturating_sub(last).to_string()),
            );
        }
        feed.replayed_to = latest;
    } else if foreign || last.is_some_and(|l| l > latest) {
        // An id this server never gave out (from before a clock change).
        feed.queued
            .push_back(Event::default().event("lagged").data("0"));
    }
    if let Some(l) = last {
        feed.replayed_to = feed.replayed_to.max(l.min(latest));
    }
    // The progress of the runs going on, as of now.
    for account in state.hub().running() {
        if feed.accounts.contains(&account)
            && let Some(p) = state.progress(account)
        {
            let p = if feed.file_accounts.contains(&account) {
                p
            } else {
                crate::sync::without_files(p)
            };
            feed.queued
                .push_back(
                    Event::default().event("sync.progress").data(
                        serde_json::json!({ "accountId": account.to_string(), "progress": p })
                            .to_string(),
                    ),
                );
        }
    }
    let stream = futures_util::stream::unfold(feed, |mut f| async move {
        f.next().await.map(|e| (Ok::<_, Infallible>(e), f))
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(heartbeat).text("ping")))
}
