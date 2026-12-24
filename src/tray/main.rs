#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod at_login;
mod icon;
mod menu;
mod message;
mod screen;
mod update;

use std::process::ExitCode;
use std::sync::mpsc;

use clap::Parser;
use terbot_agent::{Agent, DEFAULT_SERVER, checked_address, default_root, log_to_stderr};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::unbounded_channel;
use url::Url;

#[derive(Debug, Parser)]
#[command(
    name = "terbot-tray",
    version,
    about = "The Terbot app for your computer."
)]
struct Arguments {
    #[arg(long, env = "TERBOT_URL", default_value = DEFAULT_SERVER, value_parser = checked_address)]
    server: Url,
    #[arg(long, help = "Do not open a page: the computer started the app")]
    at_login: bool,
}

fn main() -> ExitCode {
    log_to_stderr();
    match start(Arguments::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("the app cannot run: {error:#}");
            message::show("Terbot cannot run on this computer.");
            ExitCode::FAILURE
        }
    }
}

fn start(arguments: Arguments) -> anyhow::Result<()> {
    if update::is_misplaced() {
        message::show("Move Terbot to your Applications folder and open it there.");
        return Ok(());
    }
    let agent = Agent::new(default_root()?)?;
    let Some(running) = agent.start()? else {
        message::show(&format!(
            "Terbot already runs. Look for its icon in the {}.",
            terbot_agent::ICON_PLACE
        ));
        return Ok(());
    };
    if !arguments.at_login
        && let Some(advice) = screen::missing()
    {
        message::show(advice);
    }

    let runtime = Runtime::new()?;
    let (screen, changes) = mpsc::channel();
    let (pressed, presses) = unbounded_channel();
    let app = runtime.spawn(app::run(
        agent,
        running,
        arguments.server,
        arguments.at_login,
        screen,
        presses,
    ));
    screen::run(changes, pressed)?;
    if let Some(app) = runtime.block_on(app)??
        && let Err(error) = update::open(&app)
    {
        tracing::error!(%error, "the new app cannot be started");
        message::show("Terbot is updated. Open it again.");
    }
    Ok(())
}
