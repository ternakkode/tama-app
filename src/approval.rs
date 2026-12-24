use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, bail};
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use terbot_agent_link::{COMPUTER_NAME_MAX_CHARS, ComputerOs};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use url::Url;

use crate::browser::open_in_browser;
use crate::folders::{Connection, delete, write_private};
use crate::mask::mask;
use crate::page;
use crate::server::{self, computers_page};

const APPROVAL_LIMIT: Duration = Duration::from_secs(10 * 60);
const PLAIN_NAME: &str = "My computer";

const OS: ComputerOs = if cfg!(target_os = "macos") {
    ComputerOs::Macos
} else if cfg!(windows) {
    ComputerOs::Windows
} else {
    ComputerOs::Linux
};

struct Expected {
    host: String,
    state: String,
    computers: Url,
    grants: mpsc::Sender<Returned>,
}

struct Returned {
    grant: String,
    accepted: oneshot::Sender<bool>,
}

struct ApprovalFile(PathBuf);

impl ApprovalFile {
    fn write(path: PathBuf, approval: &Url) -> Option<Self> {
        let written = write_private(&path, page::forwarding(approval).as_bytes());
        if let Err(error) = &written {
            tracing::warn!(
                error = mask(&format!("{error:#}")),
                "the file for the browser is not written"
            );
        }
        written.ok().map(|()| Self(path))
    }
}

impl Drop for ApprovalFile {
    fn drop(&mut self) {
        if let Err(error) = delete(&self.0) {
            tracing::warn!(
                error = mask(&format!("{error:#}")),
                "the file for the browser stays"
            );
        }
    }
}

#[derive(Deserialize)]
struct Answer {
    grant: String,
    state: String,
}

pub(crate) async fn ask(
    server: &Url,
    files: Vec<PathBuf>,
    show: impl FnOnce(&Url) -> bool,
) -> anyhow::Result<Connection> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .context("cannot listen for the browser's answer")?;
    let port = listener.local_addr()?.port();
    let state = random_text()?;
    let verifier = random_text()?;
    let approval = approval_page(server, port, &state, &verifier)?;

    let (grants, mut returned) = mpsc::channel(1);
    let expected = Arc::new(Expected {
        host: format!("127.0.0.1:{port}"),
        state,
        computers: computers_page(server),
        grants,
    });
    let routes = Router::new()
        .route("/connected", get(connected))
        .with_state(expected);
    let (stop, stopped) = oneshot::channel::<()>();
    let listening = tokio::spawn(
        axum::serve(listener, routes)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .into_future(),
    );

    let is_shown = show(&approval);
    let file = files
        .into_iter()
        .find_map(|file| ApprovalFile::write(file, &approval));
    if file.is_none() && !is_shown {
        bail!("cannot write the page for the browser");
    }
    let address = file.as_ref().map(|file| Url::from_file_path(&file.0));
    if let Some(Ok(address)) = address {
        open_in_browser(&address);
    }
    let connection = tokio::time::timeout(APPROVAL_LIMIT, async {
        let Returned { grant, accepted } = returned.recv().await.context("the listener stopped")?;
        let claimed = server::claim(server, &grant, &verifier).await;
        let _ = accepted.send(claimed.is_ok());
        claimed
    })
    .await
    .unwrap_or_else(|_| {
        Err(anyhow::anyhow!(
            "nobody approved this computer in the browser"
        ))
    });
    drop(stop);
    drop(file);
    let _ = tokio::time::timeout(Duration::from_secs(2), listening).await;
    connection
}

async fn connected(
    State(expected): State<Arc<Expected>>,
    headers: HeaderMap,
    Query(Answer { grant, state }): Query<Answer>,
) -> Response {
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    if host != Some(&expected.host) || state != expected.state || !is_grant(&grant) {
        return answer(&expected.computers, false);
    }
    let (accepted, outcome) = oneshot::channel();
    let returned = Returned { grant, accepted };
    if expected.grants.try_send(returned).is_err() {
        return answer(&expected.computers, false);
    }
    answer(&expected.computers, outcome.await.unwrap_or(false))
}

fn is_grant(text: &str) -> bool {
    text.strip_prefix("tbg_").is_some_and(|rest| {
        (16..=128).contains(&rest.len())
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    })
}

fn answer(computers: &Url, worked: bool) -> Response {
    let (status, body) = if worked {
        (StatusCode::OK, page::connected(computers))
    } else {
        (StatusCode::BAD_REQUEST, page::not_connected(computers))
    };
    let headers = [
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'",
        ),
    ];
    (status, headers, Html(body)).into_response()
}

fn approval_page(server: &Url, port: u16, state: &str, verifier: &str) -> anyhow::Result<Url> {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier));
    let mut page = server.join("/connect-computer")?;
    page.query_pairs_mut()
        .append_pair("name", &computer_name())
        .append_pair("os", OS.name())
        .append_pair("challenge", &challenge)
        .append_pair("port", &port.to_string())
        .append_pair("state", state);
    Ok(page)
}

pub(crate) fn random_text() -> anyhow::Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).context("the system gives no random numbers")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn computer_name() -> String {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("scutil");
        command.args(["--get", "ComputerName"]);
        command
    } else {
        Command::new("hostname")
    };
    let output = command.stdin(Stdio::null()).output();
    output.map_or_else(
        |_| PLAIN_NAME.to_owned(),
        |output| readable_name(&String::from_utf8_lossy(&output.stdout)),
    )
}

fn readable_name(raw: &str) -> String {
    let shown: String = raw
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_ascii_graphic() || matches!(c, ' ' | '\u{2019}'))
        .collect();
    let name: String = shown.trim().chars().take(COMPUTER_NAME_MAX_CHARS).collect();
    match name.trim() {
        "" => PLAIN_NAME.to_owned(),
        name => name.to_owned(),
    }
}
