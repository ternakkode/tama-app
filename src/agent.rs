use std::fs::File;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, bail};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};
use url::Url;

use tama_agent_link::{Program, ProgramState, ProgramStatus, Refused};

use crate::folders::{Connection, Folders, delete};
use crate::link::Greeting;
use crate::mask::mask;
use crate::programs::{Children, Launch, Programs, finish};
use crate::{approval, link, server};

const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
const STEADY_AFTER: Duration = Duration::from_secs(60);
const SIGN_IN_LIMIT: Duration = Duration::from_secs(10 * 60);
const READY_LIMIT: Duration = Duration::from_secs(90);
const SEND_TIME: Duration = Duration::from_secs(5);

pub struct Agent {
    folders: Folders,
    children: Children,
    connection: watch::Sender<Option<Connection>>,
    state: watch::Sender<State>,
}

pub struct Running {
    _lock: File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub link: Link,
    pub programs: Vec<ProgramStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Off,
    Connecting,
    Connected,
    Waiting,
    Refused(Refused),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub server: Option<Url>,
    pub computer: Option<String>,
    pub running: bool,
    pub programs: Vec<ProgramStatus>,
}

impl Agent {
    pub fn new(root: PathBuf) -> anyhow::Result<Self> {
        let folders = Folders::open(root)?;
        Ok(Self {
            connection: watch::Sender::new(folders.connection()?),
            folders,
            children: Children::default(),
            state: watch::Sender::new(State {
                link: Link::Off,
                programs: Vec::new(),
            }),
        })
    }

    pub fn state(&self) -> watch::Receiver<State> {
        self.state.subscribe()
    }

    pub fn server(&self) -> Option<Url> {
        let connection = self.connection.borrow();
        connection
            .as_ref()
            .map(|connection| connection.server.clone())
    }

    pub async fn connect(
        &self,
        server: &Url,
        show: impl FnOnce(&Url) -> bool,
    ) -> anyhow::Result<()> {
        let connection = approval::ask(server, self.folders.approval_files(), show).await?;
        self.folders.save_connection(&connection)?;
        let old = self.connection.send_replace(Some(connection));
        if let Some(old) = old
            && let Err(error) = server::remove_this_computer(&old).await
        {
            tracing::warn!(
                error = mask(&format!("{error:#}")),
                "the old connection stays in the list"
            );
        }
        Ok(())
    }

    pub async fn sign_in(&self, program: Program) -> anyhow::Result<()> {
        let launch = Launch::of(program, &self.folders)?;
        let status = tokio::process::Command::from(launch.sign_in())
            .kill_on_drop(true)
            .status()
            .await
            .context("the program could not be started")?;
        self.mark_sign_in(program, status)
    }

    pub async fn sign_in_by_browser(&self, program: Program) -> anyhow::Result<()> {
        let launch = Launch::of(program, &self.folders)?;
        let sign_in = finish(launch.sign_in_by_browser(), &self.children);
        let status = timeout(SIGN_IN_LIMIT, sign_in)
            .await
            .context("nobody signed in in the browser")??;
        self.mark_sign_in(program, status)?;

        let mut state = self.state();
        let ready = state.wait_for(|state| {
            let mut programs = state.programs.iter();
            programs.any(|known| known.program == program && known.state == ProgramState::Ready)
        });
        timeout(READY_LIMIT, ready)
            .await
            .context("the program does not say that it is signed in")??;
        Ok(())
    }

    fn mark_sign_in(&self, program: Program, status: ExitStatus) -> anyhow::Result<()> {
        if !status.success() {
            bail!("{program} did not sign in");
        }
        delete(&self.folders.refusal_mark(program))?;
        std::fs::write(self.folders.sign_in_mark(program), [])?;
        Ok(())
    }

    pub async fn status(&self) -> anyhow::Result<Status> {
        let children = Children::default();
        let programs = Programs::new(self.folders.clone(), children.clone());
        programs.check_all().await;
        children.stop().await;
        let connection = self.folders.connection()?;
        let computer = match &connection {
            Some(connection) => server::this_computer(connection).await?,
            None => None,
        };
        let programs = programs.statuses().borrow().clone().unwrap_or_default();
        Ok(Status {
            server: connection.map(|connection| connection.server),
            computer: computer.map(|computer| computer.name),
            running: self.folders.lock_running()?.is_none(),
            programs,
        })
    }

    pub async fn disconnect(&self) -> anyhow::Result<()> {
        let connection = self.connection.borrow().clone();
        if let Some(connection) = connection {
            server::remove_this_computer(&connection).await?;
            self.folders.forget_connection(&connection)?;
            self.connection.send_replace(None);
        }
        Ok(())
    }

    pub async fn no_reply_runs(&self) {
        self.children.replies.none_for(SEND_TIME).await;
    }

    pub fn start(&self) -> anyhow::Result<Option<Running>> {
        let lock = self.folders.lock_running()?;
        Ok(lock.map(|lock| Running { _lock: lock }))
    }

    pub async fn run(
        &self,
        _running: Running,
        stop: impl Future<Output = ()>,
    ) -> anyhow::Result<()> {
        for program in Program::ALL {
            self.folders.program(program)?.empty()?;
        }

        let programs = Arc::new(Programs::new(self.folders.clone(), self.children.clone()));
        tokio::select! {
            () = stop => {}
            () = programs.keep_checked() => {}
            () = self.show_programs(&programs) => {}
            () = self.follow_connection(&programs) => {}
        }
        self.children.stop().await;
        self.show_link(Link::Off);
        Ok(())
    }

    async fn follow_connection(&self, programs: &Arc<Programs>) {
        let mut connections = self.connection.subscribe();
        loop {
            let connection = connections.borrow_and_update().clone();
            let children = self.children.child();
            let stay = async {
                match &connection {
                    Some(connection) => {
                        let reason = self.stay_connected(connection, programs, &children).await;
                        self.stop_or_go_on(connection, reason);
                    }
                    None => self.show_link(Link::Off),
                }
                std::future::pending().await
            };
            tokio::select! {
                _ = connections.changed() => {}
                () = stay => {}
            }
            children.stop().await;
        }
    }

    fn stop_or_go_on(&self, connection: &Connection, reason: Refused) {
        if reason == Refused::Removed {
            let forgotten = self.folders.forget_connection(connection);
            match forgotten.and_then(|()| self.folders.connection()) {
                Ok(None) => {}
                Ok(newer) => {
                    self.connection.send_replace(newer);
                    return;
                }
                Err(error) => {
                    tracing::warn!(
                        error = format!("{error:#}"),
                        "the old connection stays saved"
                    );
                }
            }
        }
        self.show_link(Link::Refused(reason));
    }

    async fn stay_connected(
        &self,
        connection: &Connection,
        programs: &Arc<Programs>,
        children: &Children,
    ) -> Refused {
        let mut statuses = programs.statuses();
        let mut wait = FIRST_WAIT;
        loop {
            self.show_link(Link::Connecting);
            let _ = statuses.wait_for(Option::is_some).await;
            let started = Instant::now();
            let ended = self.connected_once(connection, programs, children).await;
            match ended {
                Ok(None) => {}
                Ok(Some(reason)) => return reason,
                Err(error) => {
                    tracing::info!(error = mask(&format!("{error:#}")), "the connection ended");
                }
            }
            if started.elapsed() > STEADY_AFTER {
                wait = FIRST_WAIT;
            }
            self.show_link(Link::Waiting);
            sleep((wait + jitter(wait)).min(LONGEST_WAIT)).await;
            wait = (wait * 2).min(LONGEST_WAIT);
        }
    }

    async fn connected_once(
        &self,
        connection: &Connection,
        programs: &Arc<Programs>,
        children: &Children,
    ) -> anyhow::Result<Option<Refused>> {
        self.folders.keep_sessions_only_of(connection.computer_id);
        let (socket, format) = match link::connect(connection, programs).await? {
            Greeting::Welcome(socket, format) => (socket, format),
            Greeting::Refused(reason) => return Ok(Some(reason)),
        };
        self.show_link(Link::Connected);
        let children = children.child();
        let ended = link::serve(*socket, format, programs, &children).await;
        children.stop().await;
        ended
    }

    async fn show_programs(&self, programs: &Programs) {
        let mut statuses = programs.statuses();
        statuses.mark_changed();
        while statuses.changed().await.is_ok() {
            let Some(programs) = statuses.borrow_and_update().clone() else {
                continue;
            };
            self.state.send_modify(|state| state.programs = programs);
        }
    }

    fn show_link(&self, link: Link) {
        self.state.send_if_modified(|state| {
            let changed = state.link != link;
            state.link = link;
            changed
        });
    }
}

fn jitter(wait: Duration) -> Duration {
    let mut byte = [0; 1];
    let _ = getrandom::fill(&mut byte);
    wait.mul_f64(f64::from(byte[0]) / 255.0 / 2.0)
}
