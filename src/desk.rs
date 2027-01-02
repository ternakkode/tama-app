use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tama_agent_link::{
    Answer, Ask, ErrorKind, FromComputer, Outcome, Program, REMOVED_AT_ONCE_MAX, Tools,
    VOICE_REPLY_MAX_BYTES, VoiceCommand, VoiceEvent, valid_voice_offer,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::time::timeout;
use uuid::Uuid;

use crate::mask;
use crate::programs::voice::Voice;
use crate::programs::{Children, Opening, Programs, cannot_start, could_not_start, provider_error};
use crate::session::{Order, Session, refuse};
use crate::tool_server::{Pass, ToolServer, lock};

const SESSIONS_MAX: usize = 8;
const ROOM_LIMIT: Duration = Duration::from_secs(10);
const TEXT_MAX: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct Outbox(mpsc::UnboundedSender<FromComputer>);

impl Outbox {
    pub(crate) fn new() -> (Self, mpsc::UnboundedReceiver<FromComputer>) {
        let (sender, messages) = mpsc::unbounded_channel();
        (Self(sender), messages)
    }

    pub(crate) fn send(&self, message: FromComputer) {
        let _ = self.0.send(message);
    }

    pub(crate) fn answer(&self, request: u64, answer: Answer) {
        self.send(FromComputer::Answer { request, answer });
    }

    pub(crate) fn fail(&self, request: u64, outcome: Outcome) {
        let outcome = mask::outcome(outcome);
        self.answer(request, Answer::Failed { outcome });
    }

    pub(crate) fn end_turn(&self, turn: u64, outcome: Outcome) {
        let outcome = mask::outcome(outcome);
        self.send(FromComputer::TurnEnded { turn, outcome });
    }
}

type Key = (Program, String);

pub(crate) struct Desk {
    programs: Arc<Programs>,
    children: Children,
    tool_server: Arc<ToolServer>,
    outbox: Outbox,
    room: Arc<Semaphore>,
    sessions: Mutex<HashMap<Key, Session>>,
    voice: Mutex<Option<Voice>>,
}

impl Desk {
    pub(crate) fn new(
        programs: Arc<Programs>,
        children: Children,
        tool_server: Arc<ToolServer>,
        outbox: Outbox,
    ) -> Arc<Self> {
        Arc::new(Self {
            programs,
            children,
            tool_server,
            outbox,
            room: Arc::new(Semaphore::new(SESSIONS_MAX)),
            sessions: Mutex::default(),
            voice: Mutex::default(),
        })
    }

    pub(crate) fn voice(&self, session: u64, command: VoiceCommand) {
        let mut active = lock(&self.voice);
        if let VoiceCommand::Start { sdp } = command {
            if active.as_ref().is_some_and(Voice::running) || !valid_voice_offer(&sdp) {
                self.outbox.send(FromComputer::Voice {
                    session,
                    event: VoiceEvent::Closed,
                });
                return;
            }
            *active = Some(Voice::start(
                session,
                sdp,
                self.programs.clone(),
                self.outbox.clone(),
                &self.children,
            ));
            return;
        }
        let Some(voice) = active.as_ref().filter(|v| v.session == session) else {
            return;
        };
        let keep = match command {
            VoiceCommand::Heartbeat => voice.heartbeat(),
            VoiceCommand::Reply { call, text } if text.len() <= VOICE_REPLY_MAX_BYTES => {
                voice.reply(call, text)
            }
            _ => false,
        };
        if !keep {
            *active = None;
        }
    }

    pub(crate) fn take(self: &Arc<Self>, request: u64, program: Program, ask: Ask) {
        if let Err(reason) = check(&ask) {
            self.outbox.fail(request, invalid(reason));
            return;
        }
        match ask {
            Ask::OpenSession {
                resume,
                model,
                effort,
                instructions,
                tools,
            } => {
                let opening = Opening {
                    resume,
                    model,
                    effort,
                    instructions,
                };
                self.answer_later(request, move |desk| async move {
                    desk.open(request, program, opening, tools).await
                });
            }
            Ask::Prompt {
                turn,
                session,
                text,
            } => {
                let text = without_command(text);
                let order = Order::Prompt {
                    request,
                    turn,
                    text,
                };
                self.give(program, session, order);
            }
            Ask::Join { session, text } => {
                let text = without_command(text);
                self.give(program, session, Order::Join { request, text });
            }
            Ask::Cancel { session } => self.give(program, session, Order::Cancel { request }),
            Ask::Shorten { session } => self.give(program, session, Order::Shorten { request }),
            Ask::CloseSession { session } => {
                self.answer_later(request, move |desk| async move {
                    desk.close((program, session)).await;
                    desk.outbox.answer(request, Answer::Done);
                    Ok(())
                });
            }
            Ask::RemoveSessions { sessions } => {
                self.answer_later(request, move |desk| async move {
                    for session in &sessions {
                        desk.close((program, session.clone())).await;
                    }
                    let removal = desk.programs.remove(program, &sessions, &desk.children);
                    let left = removal.await;
                    desk.outbox.answer(request, Answer::Removed { left });
                    Ok(())
                });
            }
        }
    }

    fn answer_later<F>(self: &Arc<Self>, request: u64, work: impl FnOnce(Arc<Self>) -> F)
    where
        F: Future<Output = Result<(), Outcome>> + Send + 'static,
    {
        let outbox = self.outbox.clone();
        let work = work(self.clone());
        self.children.spawn(async move {
            if let Err(outcome) = work.await {
                outbox.fail(request, outcome);
            }
        });
    }

    fn give(&self, program: Program, session: String, order: Order) {
        let found = self.with_sessions(|sessions| sessions.get(&(program, session)).cloned());
        let refused = match found {
            Some(session) => session.give(order).err(),
            None => Some(order),
        };
        if let Some(order) = refused {
            refuse(order, &self.outbox);
        }
    }

    async fn open(
        &self,
        request: u64,
        program: Program,
        opening: Opening,
        tools: Tools,
    ) -> Result<(), Outcome> {
        if !self
            .programs
            .offers(program, &opening.model, opening.effort.as_deref())
        {
            return Err(invalid(
                "this computer does not offer that model and effort",
            ));
        }
        if let Some(session) = &opening.resume {
            self.close((program, session.clone())).await;
        }
        let room = self.find_room().await?;
        let pass = match tools {
            Tools::Tama => Some(self.tool_server.pass(program).map_err(cannot_start)?),
            Tools::None => None,
        };
        let programs = self.programs.clone();
        let model = opening.model.clone();
        let sign_in_refused = move || programs.sign_in_refused(program, &model);
        let opened = self
            .programs
            .open(program, &opening, pass.as_ref(), &self.children)
            .await;
        if matches!(opened, Err(Outcome::SignInExpired)) {
            sign_in_refused();
        }
        let opened = opened?;

        let id = opened.session.clone();
        let admission = pass.as_ref().map(Pass::admission);
        let (session, work) = Session::start(
            opened,
            self.outbox.clone(),
            pass,
            room,
            self.children.replies.clone(),
            sign_in_refused,
        );
        self.children.spawn_until_done(work);
        self.with_sessions(|sessions| {
            sessions.retain(|_, session| session.is_open());
            sessions.insert((program, id.clone()), session);
        });
        let answer = Answer::Opened {
            session: id.clone(),
        };
        self.outbox.answer(request, answer);
        if let Some(admission) = admission {
            admission.send_replace(Some(id));
        }
        Ok(())
    }

    async fn find_room(&self) -> Result<OwnedSemaphorePermit, Outcome> {
        if let Ok(room) = self.room.clone().try_acquire_owned() {
            return Ok(room);
        }
        let longest_idle = self.with_sessions(|sessions| {
            sessions
                .iter()
                .filter(|(_, session)| session.is_open())
                .filter_map(|(key, session)| Some((session.idle_since()?, key.clone())))
                .min_by_key(|(since, _)| *since)
        });
        if let Some((_, key)) = longest_idle {
            self.close(key).await;
        }
        match timeout(ROOM_LIMIT, self.room.clone().acquire_owned()).await {
            Ok(Ok(room)) => Ok(room),
            _ => Err(could_not_start(format!(
                "this computer already runs {SESSIONS_MAX} sessions"
            ))),
        }
    }

    async fn close(&self, key: Key) {
        let session = self.with_sessions(|sessions| sessions.remove(&key));
        if let Some(session) = session {
            session.close().await;
        }
    }

    fn with_sessions<T>(&self, work: impl FnOnce(&mut HashMap<Key, Session>) -> T) -> T {
        work(&mut lock(&self.sessions))
    }
}

fn check(ask: &Ask) -> Result<(), &'static str> {
    let text = |text: &str| match text.len() {
        1..=TEXT_MAX => Ok(()),
        0 => Err("the text is empty"),
        _ => Err("the text is too long"),
    };
    match ask {
        Ask::OpenSession {
            resume,
            instructions,
            ..
        } => {
            text(instructions)?;
            resume.iter().try_for_each(|session| check_session(session))
        }
        Ask::Prompt {
            session,
            text: words,
            ..
        }
        | Ask::Join {
            session,
            text: words,
        } => {
            text(words)?;
            check_session(session)
        }
        Ask::Cancel { session } | Ask::Shorten { session } | Ask::CloseSession { session } => {
            check_session(session)
        }
        Ask::RemoveSessions { sessions } if sessions.len() > REMOVED_AT_ONCE_MAX => {
            Err("too many sessions at once")
        }
        Ask::RemoveSessions { sessions } => sessions
            .iter()
            .try_for_each(|session| check_session(session)),
    }
}

fn check_session(session: &str) -> Result<(), &'static str> {
    let same = Uuid::parse_str(session)
        .is_ok_and(|id| id.hyphenated().encode_lower(&mut Uuid::encode_buffer()) == session);
    same.then_some(()).ok_or("that is not a session id")
}

fn invalid(reason: &str) -> Outcome {
    provider_error(ErrorKind::InvalidRequest, reason)
}

fn without_command(text: String) -> String {
    let first_visible = text
        .chars()
        .find(|c| c.is_alphanumeric() || c.is_ascii_graphic());
    if first_visible == Some('/') {
        format!("[Message]\n{text}")
    } else {
        text
    }
}
