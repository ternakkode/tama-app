use anyhow::{Context as _, bail};
use clap::builder::{PossibleValuesParser, TypedValueParser as _};
use clap::{Parser, Subcommand};
use terbot_agent::{
    Agent, DEFAULT_SERVER, Link, Program, ProgramState, ProgramStatus, Refused, asked_to_stop,
    checked_address, default_root, log_to_stderr,
};
use url::Url;

const ABOUT: &str = "Runs your Terbot bots on your own Claude, ChatGPT or Grok account.";

const AFTER_HELP: &str = "\
How to begin:
  terbot-agent sign-in claude    Sign in to your own account (or codex, or grok)
  terbot-agent connect           Approve this computer in your browser
  terbot-agent run               Stay connected; your bots wait while this is off

Your sign-in stays on this computer. The programs get no commands, no files and
no web pages of this computer: they answer, search the web at their provider and
use Terbot's tools.";

#[derive(Debug, Parser)]
#[command(name = "terbot-agent", version, about = ABOUT, after_help = AFTER_HELP)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(about = "Connect this computer to your Terbot account")]
    Connect {
        #[arg(long, env = "TERBOT_URL", default_value = DEFAULT_SERVER, value_parser = checked_address)]
        server: Url,
    },
    #[command(about = "Sign in to your own account in one of the programs")]
    SignIn {
        #[arg(value_parser = PossibleValuesParser::new(Program::ALL.map(Program::name)).try_map(named))]
        program: Program,
    },
    #[command(about = "Stay connected until you stop it")]
    Run,
    #[command(about = "Show the connection and the programs")]
    Status,
    #[command(about = "Remove this computer from your Terbot account")]
    Disconnect,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    log_to_stderr();
    let agent = Agent::new(default_root()?)?;
    match Arguments::parse().command {
        Command::Connect { server } => {
            let show = |page: &Url| {
                println!("Approve this computer in your browser. If no page opens, go to:\n{page}");
                true
            };
            tokio::select! {
                connected = agent.connect(&server, show) => connected?,
                () = asked_to_stop() => bail!("this computer is not connected"),
            }
            println!("This computer is connected. Now start: terbot-agent run");
        }
        Command::SignIn { program } => {
            agent.sign_in(program).await?;
            println!("Signed in to {program}.");
        }
        Command::Run => run(&agent).await?,
        Command::Status => status(&agent).await?,
        Command::Disconnect => {
            agent.disconnect().await?;
            println!("This computer is no longer connected.");
        }
    }
    Ok(())
}

fn named(name: String) -> Result<Program, &'static str> {
    let mut programs = Program::ALL.into_iter();
    let program = programs.find(|program| program.name() == name);
    program.ok_or("no such program")
}

async fn run(agent: &Agent) -> anyhow::Result<()> {
    if agent.server().is_none() {
        bail!("this computer is not connected: run `terbot-agent connect`");
    }
    let running = agent
        .start()?
        .context("the app already runs on this computer")?;
    let mut refused = None;
    let stop = async {
        tokio::select! {
            () = asked_to_stop() => {}
            reason = show_until_refused(agent) => refused = reason,
        }
    };
    agent.run(running, stop).await?;
    match refused {
        None => Ok(()),
        Some(Refused::UpdateApp) => bail!("this app is too old: update it"),
        Some(Refused::Removed) => {
            bail!("this computer was removed from the account: run `terbot-agent connect`")
        }
    }
}

async fn show_until_refused(agent: &Agent) -> Option<Refused> {
    let mut state = agent.state();
    let mut shown = None;
    while state.changed().await.is_ok() {
        let link = state.borrow_and_update().link;
        if shown.replace(link) != Some(link) {
            println!("{}", words(link));
        }
        if let Link::Refused(reason) = link {
            return Some(reason);
        }
    }
    None
}

async fn status(agent: &Agent) -> anyhow::Result<()> {
    let status = agent.status().await?;
    match (&status.server, &status.computer) {
        (Some(server), Some(name)) => println!("Connected to {server} as {name}"),
        (Some(server), None) => println!("Removed from the account at {server}: connect again"),
        (None, _) => println!("Not connected: run `terbot-agent connect`"),
    }
    println!("Running: {}", if status.running { "yes" } else { "no" });
    for program in &status.programs {
        println!("{}", program_line(program));
    }
    Ok(())
}

fn program_line(status: &ProgramStatus) -> String {
    let version = status.version.as_deref().unwrap_or_default();
    let program = status.program;
    match status.state {
        ProgramState::NotInstalled => format!("{program}: not installed"),
        ProgramState::TooOld => format!("{program} {version}: too old, update it"),
        ProgramState::SignedOut => {
            format!("{program} {version}: signed out, run `terbot-agent sign-in {program}`")
        }
        ProgramState::Ready => {
            format!("{program} {version}: ready, {} models", status.models.len())
        }
    }
}

fn words(link: Link) -> &'static str {
    match link {
        Link::Off => "Stopped.",
        Link::Connecting => "Connecting.",
        Link::Connected => "Connected.",
        Link::Waiting => "Not connected. Trying again soon.",
        Link::Refused(_) => "The server refused this computer.",
    }
}
