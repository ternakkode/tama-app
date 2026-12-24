use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use terbot_agent::{
    Agent, Program, Running, State, asked_to_stop, bots_page, computers_page, open_in_browser,
};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_util::sync::CancellationToken;
use tokio_util::task::JoinMap;
use url::Url;

use crate::at_login;
use crate::menu::{Facts, Job, Menu, Wish, account, menu};
use crate::screen::{self, Change};
use crate::update::{LOOK_EVERY, look_for_updates};

struct App {
    agent: Arc<Agent>,
    server: Url,
    jobs: JoinMap<Job, anyhow::Result<()>>,
    screen: Sender<Change>,
    cannot_update: bool,
}

pub async fn run(
    agent: Agent,
    running: Running,
    server: Url,
    at_login: bool,
    screen: Sender<Change>,
    presses: UnboundedReceiver<Wish>,
) -> anyhow::Result<Option<PathBuf>> {
    let agent = Arc::new(agent);
    let stop = CancellationToken::new();
    let mut serving = tokio::spawn({
        let agent = agent.clone();
        let stop = stop.clone();
        async move { agent.run(running, stop.cancelled()).await }
    });

    let mut app = App {
        agent,
        server,
        jobs: JoinMap::new(),
        screen,
        cannot_update: false,
    };
    at_login::follow_this_file();
    if !at_login && app.agent.server().is_none() {
        app.begin(Job::Connect);
    }
    let updated = tokio::select! {
        updated = app.serve(presses) => updated,
        () = asked_to_stop() => None,
        () = screen::desktop_ended() => None,
        ended = &mut serving => return ended?.map(|()| None),
    };

    app.jobs.shutdown().await;
    stop.cancel();
    match serving.await.map_err(Into::into).flatten() {
        Err(error) if updated.is_some() => tracing::warn!("the old app ended badly: {error:#}"),
        ended => ended?,
    }
    Ok(updated)
}

impl App {
    async fn serve(&mut self, mut presses: UnboundedReceiver<Wish>) -> Option<PathBuf> {
        let mut state = self.agent.state();
        let mut updates = look_for_updates(Duration::ZERO);
        let mut ready = None;
        loop {
            let menu = self.menu(&state.borrow_and_update());
            let offered: Vec<Wish> = menu.iter().flatten().map(|row| row.wish).collect();
            if self.screen.send(Change::Menu(menu)).is_err() {
                return None;
            }
            tokio::select! {
                changed = state.changed() => if changed.is_err() {
                    return None;
                },
                Some((job, ended)) = self.jobs.join_next() => {
                    self.end(job, ended.map_err(Into::into).flatten());
                }
                Some(found) = updates.recv() => {
                    self.cannot_update = found.is_err();
                    ready = found.ok().flatten();
                }
                () = self.agent.no_reply_runs(), if ready.is_some() && self.jobs.is_empty() => {
                    if let Some(update) = ready.take() {
                        match update.install() {
                            Ok(app) => return Some(app),
                            Err(error) => {
                                tracing::warn!(%error, "the update cannot be installed");
                                self.cannot_update = true;
                                updates = look_for_updates(LOOK_EVERY);
                            }
                        }
                    }
                }
                Some(wish) = presses.recv() => match wish {
                    wish if !offered.contains(&wish) => {}
                    Wish::Quit => return None,
                    Wish::Run(job) => self.begin(job),
                    Wish::Install(program) => open(install_page(program)),
                    Wish::OpenTerbot => self.open_page(bots_page),
                    Wish::OpenComputers => self.open_page(computers_page),
                    Wish::StartAtLogin(on) => self.start_at_login(on),
                },
            }
        }
    }

    fn menu(&self, state: &State) -> Menu {
        menu(&Facts {
            state,
            jobs: self.jobs.keys().copied().collect(),
            starts_at_login: at_login::is_on(),
            cannot_update: self.cannot_update,
        })
    }

    fn begin(&mut self, job: Job) {
        let agent = self.agent.clone();
        let server = self.server.clone();
        self.jobs.spawn(job, async move {
            match job {
                Job::Connect => agent.connect(&server, |_| false).await,
                Job::Disconnect => agent.disconnect().await,
                Job::SignIn(program) => agent.sign_in_by_browser(program).await,
            }
        });
    }

    fn end(&self, job: Job, ended: anyhow::Result<()>) {
        match (job, ended) {
            (Job::Connect, Ok(())) => self.start_at_login(true),
            (_, Ok(())) => {}
            (job, Err(error)) => {
                tracing::warn!("{job:?} did not work: {error:#}");
                self.tell(match job {
                    Job::Connect => {
                        "This computer is not connected. Try again from the Terbot menu.".to_owned()
                    }
                    Job::Disconnect => {
                        "This computer is still connected. Check your internet and try again."
                            .to_owned()
                    }
                    Job::SignIn(program) => format!(
                        "{} is not signed in. Try again from the Terbot menu.",
                        account(program)
                    ),
                });
            }
        }
    }

    fn start_at_login(&self, on: bool) {
        if let Err(error) = at_login::turn(on) {
            tracing::warn!("cannot change the start at login: {error:#}");
            self.tell("Terbot cannot change what starts when you log in.".to_owned());
        }
    }

    fn open_page(&self, page: fn(&Url) -> Url) {
        let server = self.agent.server();
        open_in_browser(&page(server.as_ref().unwrap_or(&self.server)));
    }

    fn tell(&self, text: String) {
        let _ = self.screen.send(Change::Message(text));
    }
}

fn install_page(program: Program) -> &'static str {
    match program {
        Program::Claude => "https://code.claude.com/docs/en/terminal-guide",
        Program::Codex => "https://learn.chatgpt.com/docs/codex/cli",
        Program::Grok => "https://docs.grok.com/build/overview",
    }
}

fn open(page: &str) {
    if let Ok(page) = Url::parse(page) {
        open_in_browser(&page);
    }
}
