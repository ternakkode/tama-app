mod claude;
mod codex;
mod driver;
mod find;
mod grok;
mod launch;
mod process;
mod rpc;
pub(crate) mod voice;

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use futures_util::future::join_all;
use regex::Regex;
use tama_agent_link::{LISTS_MAX_BYTES, Model, Outcome, Program, ProgramState, ProgramStatus};
use tokio::sync::watch;
use tokio::time::{Instant, timeout};

pub(crate) use driver::{
    Driver, Opened, Opening, Step, cannot_start, could_not_start, provider_error,
};
pub(crate) use launch::Launch;
pub(crate) use process::{Children, Process, finish};

use crate::folders::{Folders, delete, folders_in, write_private};
use crate::mask::{self, mask};
use crate::tool_server::Pass;

const LOOK_EVERY: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);
const CHECK_AGAIN: Duration = Duration::from_secs(30);
const VERSION_LIMIT: Duration = Duration::from_secs(20);
const ANSWER_LIMIT: Duration = Duration::from_secs(60);
const MODELS_MAX_BYTES: usize = LISTS_MAX_BYTES / 4;
const FIELD_BYTES: usize = 8;

type Version = (u32, u32, u32);

fn oldest_supported(program: Program) -> Version {
    match program {
        Program::Claude => (2, 1, 358),
        Program::Codex => (0, 179, 0),
        Program::Grok => (1, 0, 116),
    }
}

pub(crate) struct Programs {
    folders: Folders,
    children: Children,
    statuses: watch::Sender<Option<Vec<ProgramStatus>>>,
}

#[derive(Default)]
struct Removal {
    left: Vec<String>,
    first_error: Option<Outcome>,
}

#[derive(PartialEq)]
struct Trace {
    file: Option<PathBuf>,
    changed: Option<SystemTime>,
    signed_in: Option<SystemTime>,
}

pub(crate) async fn watch_programs(
    mut statuses: watch::Receiver<Option<Vec<ProgramStatus>>>,
    publish: impl Fn(Vec<ProgramStatus>),
) {
    while statuses.changed().await.is_ok() {
        let Some(programs) = statuses.borrow_and_update().clone() else {
            continue;
        };
        publish(programs);
    }
}

impl Programs {
    pub(crate) fn new(folders: Folders, children: Children) -> Self {
        Self {
            folders,
            children,
            statuses: watch::Sender::new(None),
        }
    }

    pub(crate) fn statuses(&self) -> watch::Receiver<Option<Vec<ProgramStatus>>> {
        self.statuses.subscribe()
    }

    pub(crate) fn offers(&self, program: Program, model: &str, effort: Option<&str>) -> bool {
        self.statuses.borrow().iter().flatten().any(|status| {
            status.program == program
                && status.state == ProgramState::Ready
                && status.models.iter().any(|offered| {
                    offered.name == model
                        && effort
                            .is_none_or(|effort| offered.efforts.iter().any(|name| name == effort))
                })
        })
    }

    pub(crate) async fn check_all(&self) -> bool {
        let checks = join_all(Program::ALL.map(|program| self.check(program))).await;
        let all_told = checks.iter().all(Option::is_some);
        self.statuses.send_if_modified(|known| {
            let statuses: Vec<_> = Program::ALL
                .into_iter()
                .zip(checks)
                .filter_map(|(program, checked)| {
                    checked.or_else(|| {
                        known
                            .as_ref()?
                            .iter()
                            .find(|status| status.program == program)
                            .cloned()
                    })
                })
                .map(|status| self.unless_refused(status))
                .collect();
            let changed = known.as_ref() != Some(&statuses);
            *known = Some(statuses);
            changed
        });
        all_told
    }

    pub(crate) async fn keep_checked(&self) {
        let mut retry = CHECK_AGAIN;
        let mut due = Instant::now();
        let mut seen = None;
        loop {
            let folders = find::folders();
            let traces = Program::ALL.map(|program| self.trace(program, &folders));
            if due <= Instant::now() {
                let wait = if self.check_all().await {
                    retry = CHECK_AGAIN;
                    CHECK_EVERY
                } else {
                    let longer = (retry * 2).min(CHECK_EVERY);
                    std::mem::replace(&mut retry, longer)
                };
                due = Instant::now() + wait;
            } else if let Some(previous) = seen {
                let changed = Program::ALL
                    .into_iter()
                    .zip(std::iter::zip(&previous, &traces))
                    .filter(|(_, (old, new))| old != new)
                    .map(|(program, _)| self.check_one(program));
                if !join_all(changed).await.into_iter().all(|told| told) {
                    due = due.min(Instant::now() + CHECK_AGAIN);
                }
            }
            seen = Some(traces);
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    pub(crate) fn sign_in_refused(&self, program: Program, model: &str) {
        tracing::warn!(%program, "the provider refused the sign-in");
        let mark = self.folders.refusal_mark(program);
        if let Err(error) = write_private(&mark, model.as_bytes()) {
            tracing::warn!(
                error = mask(&format!("{error:#}")),
                "a refusal is not saved"
            );
        }
        self.statuses.send_if_modified(|known| {
            let mut ready = known
                .iter_mut()
                .flatten()
                .filter(|known| known.program == program && known.state == ProgramState::Ready);
            ready.next().map(sign_out).is_some()
        });
    }

    fn unless_refused(&self, mut status: ProgramStatus) -> ProgramStatus {
        let refused = self.folders.refusal_mark(status.program).exists();
        if refused && status.state == ProgramState::Ready {
            sign_out(&mut status);
        }
        status
    }

    async fn check_refusal(&self, program: Program, models: &[Model]) {
        let mark = self.folders.refusal_mark(program);
        let Ok(refused) = std::fs::read_to_string(&mark) else {
            return;
        };
        let same = models.iter().find(|model| model.name == refused);
        let Some(model) = same.or(models.first()) else {
            return;
        };
        let answer = timeout(ANSWER_LIMIT, self.try_sign_in(program, &model.name)).await;
        let accepted = matches!(
            answer,
            Ok(Ok(Outcome::Finished | Outcome::UsageLimit { .. }))
        );
        if accepted && let Err(error) = delete(&mark) {
            tracing::warn!(error = mask(&format!("{error:#}")), "a refusal stays saved");
        }
    }

    async fn try_sign_in(&self, program: Program, model: &str) -> Result<Outcome, Outcome> {
        let opening = Opening {
            resume: None,
            model: model.to_owned(),
            effort: None,
            instructions: "Answer with one word.".to_owned(),
        };
        let Opened {
            session,
            mut process,
            mut driver,
        } = self.open(program, &opening, None, &self.children).await?;
        driver.prompt("Hello".to_owned());
        let outcome = loop {
            let Some(message) = process.read().await else {
                break Outcome::ProgramEnded;
            };
            let ended = driver
                .read(message)
                .into_iter()
                .find_map(|step| match step {
                    Step::Ended(outcome) => Some(outcome),
                    Step::Forbidden(_) => Some(Outcome::ProgramEnded),
                    _ => None,
                });
            if let Some(outcome) = ended {
                break outcome;
            }
        };
        process.kill().await;
        let _ = self.remove(program, &[session], &self.children).await;
        Ok(outcome)
    }

    async fn check_one(&self, program: Program) -> bool {
        let Some(status) = self.check(program).await else {
            return false;
        };
        self.statuses.send_if_modified(|known| {
            let known = known.get_or_insert_default();
            let status = self.unless_refused(status);
            if let Some(old) = known.iter_mut().find(|old| old.program == program) {
                if *old == status {
                    return false;
                }
                *old = status;
            } else {
                known.push(status);
            }
            true
        });
        true
    }

    fn trace(&self, program: Program, folders: &[PathBuf]) -> Trace {
        let (file, changed) = find::find_in(folders, program)
            .map_or((None, None), |(file, facts)| {
                (Some(file), facts.modified().ok())
            });
        let signed_in = self
            .folders
            .sign_in_mark(program)
            .metadata()
            .and_then(|facts| facts.modified())
            .ok();
        Trace {
            file,
            changed,
            signed_in,
        }
    }

    async fn check(&self, program: Program) -> Option<ProgramStatus> {
        let mut status = ProgramStatus {
            program,
            state: ProgramState::NotInstalled,
            version: None,
            models: Vec::new(),
        };
        let launch = match Launch::installed(program, &self.folders) {
            Ok(Some(launch)) => launch,
            Ok(None) => return Some(status),
            Err(error) => {
                tracing::warn!(%program, error = mask(&format!("{error:#}")), "cannot prepare program folders");
                return None;
            }
        };
        let (shown, version) = version(&launch, &self.children).await?;
        status.version = Some(shown);
        if version < oldest_supported(program) {
            status.state = ProgramState::TooOld;
            return Some(status);
        }
        status.state = ProgramState::SignedOut;
        let models = timeout(ANSWER_LIMIT, async {
            match program {
                Program::Claude => claude::models(&launch, &self.children).await,
                Program::Codex => codex::models(&launch, &self.children).await,
                Program::Grok => grok::models(&launch, &self.children).await,
            }
        });
        match models.await {
            Ok(Ok(Some(models))) => {
                status.state = ProgramState::Ready;
                status.models = reported(models);
                self.check_refusal(program, &status.models).await;
                Some(status)
            }
            Ok(Ok(None)) => Some(status),
            Ok(Err(outcome)) => {
                tracing::warn!(%program, outcome = ?crate::mask::outcome(outcome), "cannot check a program");
                None
            }
            Err(_) => {
                tracing::warn!(%program, "a program did not answer a check");
                None
            }
        }
    }

    pub(crate) async fn open(
        &self,
        program: Program,
        opening: &Opening,
        tools: Option<&Pass>,
        children: &Children,
    ) -> Result<Opened, Outcome> {
        let launch = self.launch_checked(program)?;
        let opened = timeout(ANSWER_LIMIT, async {
            match program {
                Program::Claude => claude::open(&launch, opening, tools, children).await,
                Program::Codex => codex::open(&launch, opening, tools, children).await,
                Program::Grok => grok::open(&launch, opening, tools, children).await,
            }
        });
        opened
            .await
            .unwrap_or_else(|_| Err(could_not_start("the program did not answer")))
    }

    pub(crate) async fn remove(
        &self,
        program: Program,
        sessions: &[String],
        children: &Children,
    ) -> Vec<String> {
        let Removal { left, first_error } = self
            .try_remove(program, sessions, children)
            .await
            .unwrap_or_else(|outcome| Removal {
                left: sessions.to_vec(),
                first_error: Some(outcome),
            });
        if let Some(outcome) = first_error.filter(|_| !left.is_empty()) {
            let outcome = mask::outcome(outcome);
            tracing::warn!(%program, left = left.len(), ?outcome, "the files of removed sessions stay");
        }
        left
    }

    async fn try_remove(
        &self,
        program: Program,
        sessions: &[String],
        children: &Children,
    ) -> Result<Removal, Outcome> {
        let folders = self.folders.program(program).map_err(cannot_start)?;
        let (root, remove) = match program {
            Program::Claude => ("projects", claude::remove as fn(&[PathBuf], &str) -> _),
            Program::Grok => ("sessions", grok::remove as fn(&[PathBuf], &str) -> _),
            Program::Codex => {
                if !folders.settings.join("sessions").exists() {
                    return Ok(Removal::default());
                }
                let launch = self.launch_checked(program)?;
                return codex::remove(&launch, sessions, children).await;
            }
        };
        let root = folders.settings.join(root);
        let roots = folders_in(&root).map_err(cannot_start)?;
        let mut removal = Removal::default();
        let mut remove_from = |roots: &[PathBuf]| {
            for session in sessions {
                if let Err(error) = remove(roots, session) {
                    removal
                        .first_error
                        .get_or_insert_with(|| cannot_start(error));
                    if !removal.left.contains(session) {
                        removal.left.push(session.clone());
                    }
                }
            }
        };
        remove_from(&roots);
        let roots = if sessions.len() > 1 {
            let current = folders_in(&root).map_err(cannot_start)?;
            let added: Vec<_> = current
                .iter()
                .filter(|path| !roots.contains(path))
                .cloned()
                .collect();
            if !added.is_empty() {
                remove_from(&added);
            }
            current
        } else {
            roots
        };
        if program == Program::Grok
            && let Err(error) = grok::remove_shared(&folders.settings, &roots)
        {
            tracing::warn!(
                error = mask(&format!("{error:#}")),
                "Grok's shared files stay"
            );
        }
        Ok(removal)
    }

    fn launch_checked(&self, program: Program) -> Result<Launch, Outcome> {
        Launch::of(program, &self.folders).map_err(cannot_start)
    }
}

fn sign_out(status: &mut ProgramStatus) {
    status.state = ProgramState::SignedOut;
    status.models.clear();
}

async fn version(launch: &Launch, children: &Children) -> Option<(String, Version)> {
    let mut command = launch.command();
    command.arg("--version");
    let printed = timeout(VERSION_LIMIT, process::printed(command, children)).await;
    let found = printed.ok().flatten().and_then(|text| parse_version(&text));
    if found.is_none() {
        tracing::warn!(
            file = mask(&launch.file.to_string_lossy()),
            "a program does not tell its version"
        );
    }
    found
}

fn parse_version(text: &str) -> Option<(String, Version)> {
    let numbers = Regex::new(r"(\d{1,6})\.(\d{1,6})\.(\d{1,6})").ok()?;
    let found = numbers.captures(text)?;
    let number = |index: usize| found[index].parse().ok();
    Some((found[0].to_owned(), (number(1)?, number(2)?, number(3)?)))
}

fn reported(models: Vec<Model>) -> Vec<Model> {
    let mut bytes = 0;
    models
        .into_iter()
        .filter(is_plain)
        .take_while(|model| {
            let texts = [&model.name, &model.label, &model.description];
            let texts = texts.into_iter().chain(&model.efforts);
            bytes += FIELD_BYTES + texts.map(|text| text.len() + FIELD_BYTES).sum::<usize>();
            bytes <= MODELS_MAX_BYTES
        })
        .collect()
}

fn is_plain(model: &Model) -> bool {
    let plain = |text: &str| {
        text.len() <= 128
            && text.starts_with(|c: char| c.is_ascii_alphanumeric())
            && text.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || matches!(byte, b'.' | b'_' | b'-' | b':' | b'/' | b'[' | b']')
            })
    };
    plain(&model.name) && model.efforts.iter().all(|effort| plain(effort))
}
