use std::time::Duration;

use anyhow::{Context as _, bail};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::{Client, RequestBuilder, Response, StatusCode, redirect};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tama_agent_link::calls::{
    ACCEPTED, CallRefused, ClaimComputer, ClaimedComputer, Computer as ComputerMessage, Message,
    PROTOBUF,
};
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

impl TryFrom<ClaimedComputer> for Claimed {
    type Error = uuid::Error;

    fn try_from(claimed: ClaimedComputer) -> Result<Self, uuid::Error> {
        Ok(Self {
            computer_id: claimed.computer_id.parse()?,
            token: Secret::new(claimed.token),
        })
    }
}

impl From<ComputerMessage> for Computer {
    fn from(computer: ComputerMessage) -> Self {
        Self {
            name: computer.name,
        }
    }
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
    let approval = ClaimComputer {
        grant: Some(grant.to_owned()),
        verifier: Some(verifier.to_owned()),
    };
    let request = client()?
        .post(server.join("/v1/computers/claim")?)
        .header(CONTENT_TYPE, PROTOBUF)
        .body(approval.encode_to_vec());
    let response = send(request)
        .await?
        .context("the server did not accept the approval")?;
    let claimed: Claimed = read::<ClaimedComputer, _>(response).await?;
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
    match send(request).await? {
        Some(response) => Ok(Some(read::<ComputerMessage, _>(response).await?)),
        None => Ok(None),
    }
}

pub(crate) async fn remove_this_computer(connection: &Connection) -> anyhow::Result<()> {
    let request = client()?
        .delete(connection.server.join("/v1/computers/self")?)
        .bearer_auth(connection.token.expose());
    if send(request).await?.is_some() {
        bail!("the server did not confirm that this computer is removed");
    }
    Ok(())
}

fn client() -> anyhow::Result<Client> {
    Ok(Client::builder()
        .timeout(ANSWER_LIMIT)
        .redirect(redirect::Policy::none())
        .build()?)
}

async fn send(request: RequestBuilder) -> anyhow::Result<Option<Response>> {
    let request = request.header(ACCEPT, ACCEPTED);
    let response = request.send().await.context("cannot reach the server")?;
    let status = response.status();
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::NO_CONTENT) {
        return Ok(None);
    }
    if !status.is_success() {
        let message = refusal(response)
            .await
            .unwrap_or_else(|| "no reason given".to_owned());
        bail!("the server refused ({status}): {}", mask(&message));
    }
    Ok(Some(response))
}

async fn refusal(response: Response) -> Option<String> {
    if is_protobuf(&response) {
        let refused = CallRefused::decode(response.bytes().await.ok()?).ok()?;
        return Some(refused.message);
    }
    let body: Value = response.json().await.ok()?;
    Some(body["error"]["message"].as_str()?.to_owned())
}

async fn read<M, T>(response: Response) -> anyhow::Result<T>
where
    M: Message + Default,
    T: DeserializeOwned + TryFrom<M>,
    anyhow::Error: From<T::Error>,
{
    let is_protobuf = is_protobuf(&response);
    let read = async {
        if is_protobuf {
            Ok(T::try_from(M::decode(response.bytes().await?)?)?)
        } else {
            Ok(response.json().await?)
        }
    };
    let read: anyhow::Result<T> = read.await;
    read.context("the server's answer cannot be read")
}

fn is_protobuf(response: &Response) -> bool {
    let kind = response.headers().get(CONTENT_TYPE);
    kind.is_some_and(|kind| kind.as_bytes().starts_with(PROTOBUF.as_bytes()))
}
