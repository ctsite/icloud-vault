//! The event stream (server-sent events) that keeps the website current:
//! notifications now, sync progress later. Each user may have a few open;
//! the stream ends when the session does or the server stops.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::Stream;
use http::StatusCode;
use icv_catalog::UserId;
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
    admin: bool,
    hash: Vec<u8>,
    events: broadcast::Receiver<(u64, ServerEvent)>,
    shutdown: tokio::sync::watch::Receiver<bool>,
    check: tokio::time::Interval,
    hello: Option<Event>,
}

impl Feed {
    async fn next(&mut self) -> Option<Event> {
        if let Some(e) = self.hello.take() {
            return Some(e);
        }
        loop {
            tokio::select! {
                ev = self.events.recv() => match ev {
                    Ok((id, ev)) => {
                        let mine = match &ev.audience {
                            Audience::User(u) => *u == self.user,
                            Audience::Administrators => self.admin,
                            Audience::Everyone => true,
                        };
                        if mine {
                            return Some(
                                Event::default()
                                    .id(id.to_string())
                                    .event(ev.event)
                                    .data(ev.data.to_string()),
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
                    let hash = self.hash.clone();
                    let alive = self
                        .state
                        .db(move |c| Ok(c.reader()?.viewer_for_session(&hash)?.is_some()))
                        .await
                        .unwrap_or(false);
                    if !alive {
                        return None;
                    }
                }
            }
        }
    }
}

/// Opens the event stream (server-sent events). Events have ids and
/// names: `ready` first, then `notification` and others as they happen,
/// with JSON data; comments (`: ping`) keep it open. It ends when the
/// session does. `Last-Event-ID` (or `?lastEventId=`) is accepted; events
/// missed while disconnected are not sent again yet (`ready` tells the
/// website to reload what it shows).
#[utoipa::path(get, path = "/api/v1/events", tag = "events", params(StreamQuery),
    responses(
        (status = 200, content_type = "text/event-stream", description = "Server-sent events"),
        (status = 401, body = Problem),
        (status = 429, body = Problem, description = "`events.too_many_streams`"),
    ), security(("session" = [])))]
pub async fn open_stream(
    State(state): State<AppState>,
    SignedIn(s): SignedIn,
    ApiQuery(_q): ApiQuery<StreamQuery>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    let guard = StreamGuard::acquire(&state, s.user.id)?;
    let heartbeat = state.options().stream_heartbeat;
    let mut check = tokio::time::interval((heartbeat * 4).max(Duration::from_millis(200)));
    check.reset();
    let feed = Feed {
        _guard: guard,
        user: s.user.id,
        admin: s.user.role.is_admin(),
        hash: session_hash(&s.token),
        events: state.inner.events.subscribe(),
        shutdown: state.inner.shutdown.clone(),
        check,
        hello: Some(
            Event::default()
                .id(state
                    .inner
                    .event_id
                    .load(std::sync::atomic::Ordering::Relaxed)
                    .to_string())
                .event("ready")
                .data(serde_json::json!({ "user_id": s.user.id.get() }).to_string()),
        ),
        state,
    };
    let stream = futures_util::stream::unfold(feed, |mut f| async move {
        f.next().await.map(|e| (Ok::<_, Infallible>(e), f))
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(heartbeat).text("ping")))
}
