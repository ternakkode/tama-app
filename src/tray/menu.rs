use serde::{Deserialize, Serialize};
use terbot_agent::{Link, Program, ProgramState, Refused, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Job {
    Connect,
    Disconnect,
    SignIn(Program),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wish {
    Run(Job),
    Install(Program),
    OpenTerbot,
    OpenComputers,
    StartAtLogin(bool),
    Quit,
}

pub type Menu = Vec<Vec<Row>>;

#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub text: String,
    pub wish: Wish,
    pub checked: Option<bool>,
}

pub struct Facts<'a> {
    pub state: &'a State,
    pub jobs: Vec<Job>,
    pub starts_at_login: bool,
    pub cannot_update: bool,
}

pub fn menu(facts: &Facts) -> Menu {
    let accounts = Program::ALL.map(|program| account_row(program, facts));
    vec![
        vec![link_row(facts)],
        accounts.into(),
        vec![computer_row(facts), row("Open Terbot", Wish::OpenTerbot)],
        vec![
            Row {
                checked: Some(facts.starts_at_login),
                ..row(
                    "Start when I log in",
                    Wish::StartAtLogin(!facts.starts_at_login),
                )
            },
            row("Quit", Wish::Quit),
        ],
    ]
}

pub fn account(program: Program) -> &'static str {
    match program {
        Program::Claude => "Claude",
        Program::Codex => "ChatGPT",
        Program::Grok => "Grok",
    }
}

fn link_row(facts: &Facts) -> Row {
    match facts.state.link {
        Link::Connected if facts.cannot_update => {
            row("Connected. Update the app\u{2026}", Wish::OpenComputers)
        }
        Link::Connected => row("Connected", Wish::OpenComputers),
        Link::Connecting | Link::Waiting => row("Connecting", Wish::OpenComputers),
        Link::Off | Link::Refused(Refused::Removed) => {
            row("Not connected", Wish::Run(Job::Connect))
        }
        Link::Refused(Refused::UpdateApp) => row("Update the app\u{2026}", Wish::OpenComputers),
    }
}

fn account_row(program: Program, facts: &Facts) -> Row {
    let sign_in = Job::SignIn(program);
    let mut known = facts.state.programs.iter();
    let state = known
        .find(|status| status.program == program)
        .map(|status| status.state);
    let (words, wish) = match state {
        _ if facts.jobs.contains(&sign_in) => {
            ("Finish in your browser\u{2026}", Wish::Run(sign_in))
        }
        None => ("Checking", Wish::OpenComputers),
        Some(ProgramState::Ready) => ("Ready", Wish::OpenComputers),
        Some(ProgramState::SignedOut) => ("Sign in\u{2026}", Wish::Run(sign_in)),
        Some(ProgramState::TooOld) => ("Update needed\u{2026}", Wish::Install(program)),
        Some(ProgramState::NotInstalled) => ("Not installed\u{2026}", Wish::Install(program)),
    };
    row(&format!("{}: {words}", account(program)), wish)
}

fn computer_row(facts: &Facts) -> Row {
    if facts.jobs.contains(&Job::Connect) {
        return row("Approve in your browser\u{2026}", Wish::Run(Job::Connect));
    }
    match facts.state.link {
        Link::Off | Link::Refused(Refused::Removed) => {
            row("Connect this computer\u{2026}", Wish::Run(Job::Connect))
        }
        _ => row("Disconnect this computer", Wish::Run(Job::Disconnect)),
    }
}

fn row(text: &str, wish: Wish) -> Row {
    Row {
        text: text.to_owned(),
        wish,
        checked: None,
    }
}
