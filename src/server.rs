use std::time::Duration;

use anyhow::{Context as _, bail};
use reqwest::{Client, RequestBuilder, StatusCode, redirect};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::{Host, Url};
use uuid::Uuid;

use crate::folders::Connection;
use crate::mask::{Secret, mask};

pub const DEFAULT_SERVER: &str = "https://usetama.xyz";

const ANSWER_LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, Deserialize)]
pub(crate) struct Computer {
    pub name: String,
}

#[derive(Deserialize)]
struct Claimed {
    computer_id: Uuid,
    token: Secret,
}

pub fn checked_address(address: &str) -> anyhow::Result<Url> {
    let url = Url::parse(address).context("the server address is not a web address")?;
    let own_computer = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => name == "localhost",
        None => false,
    };
    match url.scheme() {
        "https" => Ok(url),
        "http" if own_computer => Ok(url),
        _ => bail!("the server address must start with https://"),
    }
}

pub fn bots_page(server: &Url) -> Url {
    page(server, "/app/bots")
}

pub fn computers_page(server: &Url) -> Url {
    page(server, "/app/bots/computers")
}

fn page(server: &Url, path: &str) -> Url {
    let mut page = server.clone();
    page.set_path(path);
    page.set_query(None);
    page.set_fragment(None);
    page
}

pub(crate) async fn claim(server: &Url, grant: &str, verifier: &str) -> anyhow::Result<Connection> {
    let request = client()?
        .post(server.join("/v1/computers/claim")?)
        .json(&json!({"grant": grant, "verifier": verifier}));
    let claimed: Claimed = answer(request)
        .await?
        .context("the server did not accept the approval")?;
    Ok(Connection {
        server: server.clone(),
        computer_id: claimed.computer_id,
        token: claimed.token,
    })
}

pub(crate) async fn this_computer(connection: &Connection) -> anyhow::Result<Option<Computer>> {
    let request = client()?
        .get(connection.server.join("/v1/computers/self")?)
        .bearer_auth(connection.token.expose());
    answer(request).await
}

pub(crate) async fn remove_this_computer(connection: &Connection) -> anyhow::Result<()> {
    let request = client()?
        .delete(connection.server.join("/v1/computers/self")?)
        .bearer_auth(connection.token.expose());
    let _: Option<Value> = answer(request).await?;
    Ok(())
}

fn client() -> anyhow::Result<Client> {
    Ok(Client::builder()
        .timeout(ANSWER_LIMIT)
        .redirect(redirect::Policy::none())
        .build()?)
}

async fn answer<T: DeserializeOwned>(request: RequestBuilder) -> anyhow::Result<Option<T>> {
    let response = request.send().await.context("cannot reach the server")?;
    let status = response.status();
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::NO_CONTENT) {
        return Ok(None);
    }
    if !status.is_success() {
        let body: Value = response.json().await.unwrap_or_default();
        let message = body["error"]["message"]
            .as_str()
            .unwrap_or("no reason given");
        bail!("the server refused ({status}): {}", mask(message));
    }
    let body = response
        .json()
        .await
        .context("the server's answer cannot be read")?;
    Ok(Some(body))
}
