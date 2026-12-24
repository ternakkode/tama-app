use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::Value;
use terbot_agent_link::{FromComputer, Program, TOOL_CALLS_AT_ONCE_MAX, TOOL_REPLY_SECONDS};
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot, watch};
use tokio::time::timeout;

use crate::approval::random_text;
use crate::desk::Outbox;
use crate::programs::Children;

const BODY_MAX: usize = 3 * 1024 * 1024;
const OPENING_LIMIT: Duration = Duration::from_secs(60);
pub(crate) const REPLY_LIMIT: Duration = Duration::from_secs(TOOL_REPLY_SECONDS);

pub(crate) struct ToolServer {
    host: String,
    doors: Mutex<HashMap<String, Door>>,
    room: Arc<Semaphore>,
    waiting: Mutex<HashMap<u64, Waiting>>,
    next_call: AtomicU64,
    outbox: Outbox,
}

#[derive(Clone)]
struct Door {
    program: Program,
    session: watch::Receiver<Option<String>>,
}

struct Waiting {
    reply: oneshot::Sender<Reply>,
    _room: OwnedSemaphorePermit,
}

struct Reply {
    status: u16,
    body: String,
}

pub(crate) struct Pass {
    server: Arc<ToolServer>,
    token: String,
    session: watch::Sender<Option<String>>,
}

impl Pass {
    pub(crate) fn address(&self) -> String {
        format!("http://{}/mcp", self.server.host)
    }

    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    pub(crate) fn admission(&self) -> watch::Sender<Option<String>> {
        self.session.clone()
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        lock(&self.server.doors).remove(&self.token);
    }
}

impl ToolServer {
    pub(crate) async fn start(children: &Children, outbox: Outbox) -> anyhow::Result<Arc<Self>> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let server = Arc::new(Self {
            host: listener.local_addr()?.to_string(),
            doors: Mutex::default(),
            room: Arc::new(Semaphore::new(TOOL_CALLS_AT_ONCE_MAX)),
            waiting: Mutex::default(),
            next_call: AtomicU64::new(1),
            outbox,
        });
        let routes = Router::new()
            .route("/mcp", post(pass_on))
            .with_state(server.clone());
        children.spawn(async move {
            if let Err(error) = axum::serve(listener, routes).await {
                tracing::error!(%error, "the tool server stopped");
            }
        });
        Ok(server)
    }

    pub(crate) fn pass(self: &Arc<Self>, program: Program) -> anyhow::Result<Pass> {
        let token = random_text()?;
        let (session, opened) = watch::channel(None);
        let door = Door {
            program,
            session: opened,
        };
        lock(&self.doors).insert(token.clone(), door);
        Ok(Pass {
            server: self.clone(),
            token,
            session,
        })
    }

    pub(crate) fn reply(&self, call: u64, status: u16, body: String) {
        if let Some(waiting) = lock(&self.waiting).remove(&call) {
            let _ = waiting.reply.send(Reply { status, body });
        }
    }

    fn door(&self, headers: &HeaderMap) -> Option<Door> {
        let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
        if text(header::HOST) != Some(&self.host) || headers.contains_key(header::ORIGIN) {
            return None;
        }
        let token = text(header::AUTHORIZATION)?.strip_prefix("Bearer ")?;
        lock(&self.doors).get(token).cloned()
    }

    async fn ask(
        &self,
        mut door: Door,
        body: String,
        room: OwnedSemaphorePermit,
    ) -> Result<Reply, StatusCode> {
        let session = timeout(OPENING_LIMIT, door.session.wait_for(Option::is_some))
            .await
            .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
            .map_err(|_| StatusCode::GONE)?
            .clone()
            .ok_or(StatusCode::GONE)?;
        let call = self.next_call.fetch_add(1, Ordering::Relaxed);
        let (sender, reply) = oneshot::channel();
        let waiting = Waiting {
            reply: sender,
            _room: room,
        };
        lock(&self.waiting).insert(call, waiting);
        self.outbox.send(FromComputer::ToolRequest {
            call,
            program: door.program,
            session,
            body,
        });
        tokio::select! {
            reply = timeout(REPLY_LIMIT, reply) => reply
                .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
                .map_err(|_| StatusCode::BAD_GATEWAY),
            _ = door.session.wait_for(Option::is_none) => Err(StatusCode::GONE),
        }
    }
}

async fn pass_on(
    State(server): State<Arc<ToolServer>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some(door) = server.door(&headers) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let Ok(room) = server.room.clone().acquire_owned().await else {
        return StatusCode::GONE.into_response();
    };
    let Ok(body) = to_bytes(body, BODY_MAX).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let Some(body) = one_call(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match server.ask(door, body, room).await {
        Ok(reply) => {
            let status = StatusCode::from_u16(reply.status)
                .ok()
                .filter(|status| !status.is_informational() && !status.is_redirection())
                .unwrap_or(StatusCode::BAD_GATEWAY);
            let json = [(header::CONTENT_TYPE, "application/json")];
            (status, json, Body::from(reply.body)).into_response()
        }
        Err(status) => status.into_response(),
    }
}

fn one_call(body: &[u8]) -> Option<String> {
    let call: Value = serde_json::from_slice(body).ok()?;
    (call["jsonrpc"] == "2.0" && call["method"].is_string())
        .then(|| String::from_utf8(body.to_vec()).ok())
        .flatten()
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
