use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use futures_util::{SinkExt as _, StreamExt as _};
use tama_agent_link::{
    Format, Frame, FromComputer, FromServer, MAX_MESSAGE_BYTES, PROTOCOLS_HEADER, ProgramStatus,
    Received, Refused, SILENT_AFTER_SECONDS,
};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::{HeaderValue, StatusCode, header};
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Error as SocketError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config};

use crate::desk::{Desk, Outbox};
use crate::folders::Connection;
use crate::programs::{Children, Programs};
use crate::tool_server::ToolServer;

const CONNECT_LIMIT: Duration = Duration::from_secs(20);
const SILENT_AFTER: Duration = Duration::from_secs(SILENT_AFTER_SECONDS);
const TOO_LARGE: u16 = 413;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(crate) enum Greeting {
    Welcome(Box<Socket>, Format),
    Refused(Refused),
}

pub(crate) async fn connect(
    connection: &Connection,
    programs: &Programs,
) -> anyhow::Result<Greeting> {
    let mut address = connection.server.join("/v1/computers/link")?;
    let scheme = if address.scheme() == "http" {
        "ws"
    } else {
        "wss"
    };
    if address.set_scheme(scheme).is_err() {
        bail!("the server address cannot carry the connection");
    }
    let mut request = address.as_str().into_client_request()?;
    let mut token = HeaderValue::from_str(&format!("Bearer {}", connection.token.expose()))?;
    token.set_sensitive(true);
    request.headers_mut().insert(header::AUTHORIZATION, token);
    let limits = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));

    timeout(CONNECT_LIMIT, async {
        let (mut socket, answer) =
            match connect_async_with_config(request, Some(limits), true).await {
                Ok(connected) => connected,
                Err(SocketError::Http(answer)) if answer.status() == StatusCode::UNAUTHORIZED => {
                    return Ok(Greeting::Refused(Refused::Removed));
                }
                Err(error) => return Err(error).context("cannot reach the server"),
            };
        let offered = answer.headers().get(PROTOCOLS_HEADER);
        let format = Format::chosen(offered.and_then(|offered| offered.to_str().ok()));
        let hello = FromComputer::Hello {
            protocol: format.protocol(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            programs: programs.statuses().borrow().clone().unwrap_or_default(),
        };
        socket.send(to_send(hello.write(format)?)).await?;
        while let Some(message) = socket.next().await {
            let message = message?;
            if let Message::Close(frame) = message {
                return Err(closed(frame));
            }
            let Some(message) = received(&message, format) else {
                continue;
            };
            return match FromServer::read(message)? {
                FromServer::Welcome => Ok(Greeting::Welcome(Box::new(socket), format)),
                FromServer::Refused { reason } => Ok(Greeting::Refused(reason)),
                _ => bail!("the server did not answer the greeting"),
            };
        }
        bail!("the server closed the connection")
    })
    .await
    .context("the server did not answer in time")?
}

pub(crate) async fn serve(
    socket: Socket,
    format: Format,
    programs: &Arc<Programs>,
    children: &Children,
) -> anyhow::Result<Option<Refused>> {
    let (outbox, mut messages) = Outbox::new();
    let tool_server = ToolServer::start(children, outbox.clone()).await?;
    let desk = Desk::new(
        programs.clone(),
        children.clone(),
        tool_server.clone(),
        outbox.clone(),
    );
    children.spawn(tell_changes(programs.statuses(), outbox));
    let (mut sink, mut stream) = socket.split();

    let send = async {
        while let Some(message) = messages.recv().await {
            let tool_call = match &message {
                FromComputer::ToolRequest { call, .. } => Some(*call),
                _ => None,
            };
            let frame = message.write(format)?;
            if frame.len() <= MAX_MESSAGE_BYTES {
                timeout(SILENT_AFTER, sink.send(to_send(frame)))
                    .await
                    .context("the server does not take messages")??;
            } else if let Some(call) = tool_call {
                tool_server.reply(call, TOO_LARGE, String::new());
            } else {
                tracing::warn!("a message is too large and is left out");
            }
        }
        Ok(None)
    };
    let receive = async {
        loop {
            let message = timeout(SILENT_AFTER, stream.next())
                .await
                .context("the server went silent")?
                .context("the server closed the connection")??;
            if let Message::Close(frame) = message {
                return Err(closed(frame));
            }
            let Some(message) = received(&message, format) else {
                continue;
            };
            match FromServer::read(message) {
                Ok(FromServer::Voice { session, command }) => desk.voice(session, command),
                Ok(FromServer::Request {
                    request,
                    program,
                    ask,
                }) => desk.take(request, program, ask),
                Ok(FromServer::ToolReply { call, status, body }) => {
                    tool_server.reply(call, status, body);
                }
                Ok(FromServer::Refused { reason }) => return Ok(Some(reason)),
                Ok(FromServer::Welcome) => {}
                Err(_) => tracing::warn!("a message from the server cannot be read"),
            }
        }
    };
    tokio::select! {
        ended = send => ended,
        ended = receive => ended,
    }
}

async fn tell_changes(mut statuses: watch::Receiver<Option<Vec<ProgramStatus>>>, outbox: Outbox) {
    statuses.mark_changed();
    while statuses.changed().await.is_ok() {
        let Some(programs) = statuses.borrow_and_update().clone() else {
            continue;
        };
        outbox.send(FromComputer::Programs { programs });
    }
}

fn received(message: &Message, format: Format) -> Option<Received<'_>> {
    let received = match message {
        Message::Text(text) => Received::Text(text),
        Message::Binary(bytes) => Received::Binary(bytes),
        _ => return None,
    };
    Some(received).filter(|received| received.format() == format)
}

fn to_send(frame: Frame) -> Message {
    match frame {
        Frame::Text(text) => Message::text(text),
        Frame::Binary(bytes) => Message::binary(bytes),
    }
}

fn closed(frame: Option<CloseFrame>) -> anyhow::Error {
    match frame {
        Some(frame) => anyhow!(
            "the server closed the connection: {} {}",
            frame.code,
            frame.reason
        ),
        None => anyhow!("the server closed the connection"),
    }
}
