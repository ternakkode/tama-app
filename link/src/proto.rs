use std::sync::LazyLock;

use jiff::Timestamp as Time;
use prost_reflect::DescriptorPool;
use prost_types::Timestamp;

use crate::{self as link, Unreadable};

include!(concat!(env!("OUT_DIR"), "/tama.link.v1.rs"));

static DESCRIPTORS: LazyLock<DescriptorPool> = LazyLock::new(|| {
    DescriptorPool::decode(include_bytes!(concat!(env!("OUT_DIR"), "/descriptors.bin")).as_slice())
        .expect("the build writes valid descriptors")
});

const NANOS: i128 = 1_000_000_000;

macro_rules! words {
    ($ours:ident, $theirs:ident, $field:literal, [$($word:ident),*]) => {
        impl From<link::$ours> for i32 {
            fn from(word: link::$ours) -> Self {
                match word {
                    $(link::$ours::$word => $theirs::$word.into(),)*
                }
            }
        }

        impl TryFrom<i32> for link::$ours {
            type Error = Unreadable;

            fn try_from(number: i32) -> Result<Self, Unreadable> {
                match $theirs::try_from(number) {
                    $(Ok($theirs::$word) => Ok(Self::$word),)*
                    Ok($theirs::Unspecified) | Err(_) => Err(Unreadable::Field($field)),
                }
            }
        }
    };
}

words!(Program, Program, "program", [Claude, Codex, Grok]);
words!(
    ProgramState,
    ProgramState,
    "state",
    [NotInstalled, TooOld, SignedOut, Ready]
);
words!(ComputerOs, ComputerOs, "os", [Macos, Windows, Linux]);
words!(Refused, RefusedReason, "reason", [UpdateApp, Removed]);
words!(Tools, Tools, "tools", [Tama, None]);
words!(ToolOwner, ToolOwner, "owner", [Tama, Provider]);
words!(
    ErrorKind,
    ErrorKind,
    "error",
    [
        Account,
        ModelNotFound,
        InvalidRequest,
        ConversationTooLong,
        ContentRefused,
        Unavailable,
        ForbiddenTool,
        Protocol,
        SessionBusy,
        Other
    ]
);

fn needed<T>(value: Option<T>, name: &'static str) -> Result<T, Unreadable> {
    value.ok_or(Unreadable::Field(name))
}

fn number(value: u64, name: &'static str) -> Result<u64, Unreadable> {
    needed((value > 0).then_some(value), name)
}

fn all<T, U: TryFrom<T, Error = Unreadable>>(values: Vec<T>) -> Result<Vec<U>, Unreadable> {
    values.into_iter().map(U::try_from).collect()
}

fn each<T, U: From<T>>(values: Vec<T>) -> Vec<U> {
    values.into_iter().map(U::from).collect()
}

impl From<link::FromComputer> for FromComputer {
    fn from(message: link::FromComputer) -> Self {
        use from_computer::Message;

        let message = match message {
            link::FromComputer::Hello {
                protocol,
                app_version,
                programs,
            } => Message::Hello(Hello {
                protocol,
                app_version,
                programs: each(programs),
            }),
            link::FromComputer::Programs { programs } => Message::Programs(Programs {
                programs: each(programs),
            }),
            link::FromComputer::Answer { request, answer } => Message::Answer(RequestAnswer {
                request,
                answer: Some(answer.into()),
            }),
            link::FromComputer::TurnEvent { turn, event } => Message::TurnEvent(TurnEvent {
                turn,
                event: Some(event.into()),
            }),
            link::FromComputer::TurnEnded { turn, outcome } => Message::TurnEnded(TurnEnded {
                turn,
                outcome: Some(outcome.into()),
            }),
            link::FromComputer::ToolRequest {
                call,
                program,
                session,
                body,
            } => Message::ToolRequest(ToolRequest {
                call,
                program: program.into(),
                session,
                mcp_json: body,
            }),
            link::FromComputer::Voice { session, event } => Message::Voice(ComputerVoice {
                session,
                event: Some(event.into()),
            }),
        };
        Self {
            message: Some(message),
        }
    }
}

impl TryFrom<FromComputer> for link::FromComputer {
    type Error = Unreadable;

    fn try_from(message: FromComputer) -> Result<Self, Unreadable> {
        use from_computer::Message;

        Ok(match needed(message.message, "message")? {
            Message::Hello(hello) => Self::Hello {
                protocol: hello.protocol,
                app_version: hello.app_version,
                programs: all(hello.programs)?,
            },
            Message::Programs(Programs { programs }) => Self::Programs {
                programs: all(programs)?,
            },
            Message::Answer(RequestAnswer { request, answer }) => Self::Answer {
                request: number(request, "request")?,
                answer: needed(answer, "answer")?.try_into()?,
            },
            Message::TurnEvent(TurnEvent { turn, event }) => Self::TurnEvent {
                turn: number(turn, "turn")?,
                event: needed(event, "event")?.try_into()?,
            },
            Message::TurnEnded(TurnEnded { turn, outcome }) => Self::TurnEnded {
                turn: number(turn, "turn")?,
                outcome: needed(outcome, "outcome")?.try_into()?,
            },
            Message::ToolRequest(asked) => Self::ToolRequest {
                call: number(asked.call, "call")?,
                program: asked.program.try_into()?,
                session: asked.session,
                body: asked.mcp_json,
            },
            Message::Voice(ComputerVoice { session, event }) => Self::Voice {
                session: number(session, "session")?,
                event: needed(event, "event")?.try_into()?,
            },
        })
    }
}

impl From<link::FromServer> for FromServer {
    fn from(message: link::FromServer) -> Self {
        use from_server::Message;

        let message = match message {
            link::FromServer::Welcome => Message::Welcome(Welcome {}),
            link::FromServer::Refused { reason } => Message::Refused(ConnectionRefused {
                reason: reason.into(),
            }),
            link::FromServer::Request {
                request,
                program,
                ask,
            } => Message::Request(Request {
                request,
                program: program.into(),
                ask: Some(ask.into()),
            }),
            link::FromServer::ToolReply { call, status, body } => Message::ToolReply(ToolReply {
                call,
                status: status.into(),
                mcp_json: body,
            }),
            link::FromServer::Voice { session, command } => Message::Voice(ServerVoice {
                session,
                command: Some(command.into()),
            }),
        };
        Self {
            message: Some(message),
        }
    }
}

impl TryFrom<FromServer> for link::FromServer {
    type Error = Unreadable;

    fn try_from(message: FromServer) -> Result<Self, Unreadable> {
        use from_server::Message;

        Ok(match needed(message.message, "message")? {
            Message::Welcome(Welcome {}) => Self::Welcome,
            Message::Refused(ConnectionRefused { reason }) => Self::Refused {
                reason: reason.try_into()?,
            },
            Message::Request(asked) => Self::Request {
                request: number(asked.request, "request")?,
                program: asked.program.try_into()?,
                ask: needed(asked.ask, "ask")?.try_into()?,
            },
            Message::ToolReply(reply) => Self::ToolReply {
                call: number(reply.call, "call")?,
                status: reply
                    .status
                    .try_into()
                    .map_err(|_| Unreadable::Field("status"))?,
                body: reply.mcp_json,
            },
            Message::Voice(ServerVoice { session, command }) => Self::Voice {
                session: number(session, "session")?,
                command: needed(command, "command")?.try_into()?,
            },
        })
    }
}

impl From<link::ProgramStatus> for ProgramStatus {
    fn from(status: link::ProgramStatus) -> Self {
        Self {
            program: status.program.into(),
            state: status.state.into(),
            version: status.version,
            models: each(status.models),
        }
    }
}

impl TryFrom<ProgramStatus> for link::ProgramStatus {
    type Error = Unreadable;

    fn try_from(status: ProgramStatus) -> Result<Self, Unreadable> {
        Ok(Self {
            program: status.program.try_into()?,
            state: status.state.try_into()?,
            version: status.version,
            models: all(status.models)?,
        })
    }
}

macro_rules! same_fields {
    ($name:ident { $($text:ident),* } { $($number:ident),* }) => {
        impl From<link::$name> for $name {
            fn from(value: link::$name) -> Self {
                Self {
                    $($text: value.$text,)*
                    $($number: Some(value.$number),)*
                }
            }
        }

        impl TryFrom<$name> for link::$name {
            type Error = Unreadable;

            fn try_from(value: $name) -> Result<Self, Unreadable> {
                Ok(Self {
                    $($text: value.$text,)*
                    $($number: needed(value.$number, stringify!($number))?,)*
                })
            }
        }
    };
}

same_fields!(Model { name, label, description, efforts } {});
same_fields!(ModelUsage { model } { new_input, reused_input, stored_for_reuse, output });
same_fields!(Context {} { used_tokens, size_tokens });

impl From<link::Answer> for request_answer::Answer {
    fn from(answer: link::Answer) -> Self {
        match answer {
            link::Answer::Done => Self::Done(Done {}),
            link::Answer::Removed { left } => Self::Removed(SessionsRemoved { left }),
            link::Answer::Opened { session } => Self::Opened(SessionOpened { session }),
            link::Answer::Joined { joined } => Self::Joined(TextJoined {
                joined: Some(joined),
            }),
            link::Answer::Shortened { context } => Self::Shortened(ConversationShortened {
                context: context.map(Context::from),
            }),
            link::Answer::Failed { outcome } => Self::Failed(outcome.into()),
        }
    }
}

impl TryFrom<request_answer::Answer> for link::Answer {
    type Error = Unreadable;

    fn try_from(answer: request_answer::Answer) -> Result<Self, Unreadable> {
        use request_answer::Answer;

        Ok(match answer {
            Answer::Done(Done {}) => Self::Done,
            Answer::Removed(SessionsRemoved { left }) => Self::Removed { left },
            Answer::Opened(SessionOpened { session }) => Self::Opened { session },
            Answer::Joined(TextJoined { joined }) => Self::Joined {
                joined: needed(joined, "joined")?,
            },
            Answer::Shortened(ConversationShortened { context }) => Self::Shortened {
                context: context.map(link::Context::try_from).transpose()?,
            },
            Answer::Failed(outcome) => Self::Failed {
                outcome: outcome.try_into()?,
            },
        })
    }
}

impl From<link::Event> for turn_event::Event {
    fn from(event: link::Event) -> Self {
        match event {
            link::Event::Alive => Self::Alive(Alive {}),
            link::Event::Text { text } => Self::Text(text),
            link::Event::Thinking { text } => Self::Thinking(text),
            link::Event::ToolStarted {
                call_id,
                name,
                owner,
                arguments,
            } => Self::ToolStarted(ToolStarted {
                call_id,
                name,
                owner: owner.into(),
                arguments_json: arguments.to_string(),
            }),
            link::Event::ToolArguments { call_id, arguments } => {
                Self::ToolArguments(ToolArguments {
                    call_id,
                    arguments_json: arguments.to_string(),
                })
            }
            link::Event::ToolFinished { call_id, name, ok } => Self::ToolFinished(ToolFinished {
                call_id,
                name,
                ok: Some(ok),
            }),
            link::Event::Refused { tool, request } => Self::Refused(ToolRefused { tool, request }),
            link::Event::Usage { usage } => Self::Usage(usage.into()),
        }
    }
}

impl TryFrom<turn_event::Event> for link::Event {
    type Error = Unreadable;

    fn try_from(event: turn_event::Event) -> Result<Self, Unreadable> {
        use turn_event::Event;

        Ok(match event {
            Event::Alive(Alive {}) => Self::Alive,
            Event::Text(text) => Self::Text { text },
            Event::Thinking(text) => Self::Thinking { text },
            Event::ToolStarted(started) => Self::ToolStarted {
                call_id: started.call_id,
                name: started.name,
                owner: started.owner.try_into()?,
                arguments: serde_json::from_str(&started.arguments_json)?,
            },
            Event::ToolArguments(ToolArguments {
                call_id,
                arguments_json,
            }) => Self::ToolArguments {
                call_id,
                arguments: serde_json::from_str(&arguments_json)?,
            },
            Event::ToolFinished(ToolFinished { call_id, name, ok }) => Self::ToolFinished {
                call_id,
                name,
                ok: needed(ok, "ok")?,
            },
            Event::Refused(ToolRefused { tool, request }) => Self::Refused { tool, request },
            Event::Usage(usage) => Self::Usage {
                usage: usage.try_into()?,
            },
        })
    }
}

impl From<link::Usage> for Usage {
    fn from(usage: link::Usage) -> Self {
        let cost = usage.cost_usd.filter(|cost| cost.is_finite());
        Self {
            models: each(usage.models),
            cost_usd: cost.map(|cost| cost.to_string()),
            context: usage.context.map(Context::from),
            shortened: usage.shortened,
        }
    }
}

impl TryFrom<Usage> for link::Usage {
    type Error = Unreadable;

    fn try_from(usage: Usage) -> Result<Self, Unreadable> {
        Ok(Self {
            models: all(usage.models)?,
            cost_usd: usage.cost_usd.as_deref().map(decimal).transpose()?,
            context: usage.context.map(link::Context::try_from).transpose()?,
            shortened: usage.shortened,
        })
    }
}

fn decimal(text: &str) -> Result<f64, Unreadable> {
    let is_plain = text
        .bytes()
        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'-'));
    let number = text.parse().ok().filter(|number: &f64| number.is_finite());
    needed(number.filter(|_| is_plain), "cost_usd")
}

impl From<link::Outcome> for Outcome {
    fn from(outcome: link::Outcome) -> Self {
        use outcome::Outcome;

        let outcome = match outcome {
            link::Outcome::Finished => Outcome::Finished(Finished {}),
            link::Outcome::Cancelled => Outcome::Cancelled(Cancelled {}),
            link::Outcome::UsageLimit { resets_at } => Outcome::UsageLimit(UsageLimit {
                resets_at: resets_at.map(time_to_send),
            }),
            link::Outcome::SignInExpired => Outcome::SignInExpired(SignInExpired {}),
            link::Outcome::ProviderError { error, detail } => {
                Outcome::ProviderError(ProviderError {
                    error: error.into(),
                    detail,
                })
            }
            link::Outcome::CouldNotStart { reason } => {
                Outcome::CouldNotStart(CouldNotStart { reason })
            }
            link::Outcome::ProgramEnded => Outcome::ProgramEnded(ProgramEnded {}),
        };
        Self {
            outcome: Some(outcome),
        }
    }
}

impl TryFrom<Outcome> for link::Outcome {
    type Error = Unreadable;

    fn try_from(outcome: Outcome) -> Result<Self, Unreadable> {
        use outcome::Outcome;

        Ok(match needed(outcome.outcome, "outcome")? {
            Outcome::Finished(Finished {}) => Self::Finished,
            Outcome::Cancelled(Cancelled {}) => Self::Cancelled,
            Outcome::UsageLimit(UsageLimit { resets_at }) => Self::UsageLimit {
                resets_at: resets_at.map(time_received).transpose()?,
            },
            Outcome::SignInExpired(SignInExpired {}) => Self::SignInExpired,
            Outcome::ProviderError(ProviderError { error, detail }) => Self::ProviderError {
                error: error.try_into()?,
                detail,
            },
            Outcome::CouldNotStart(CouldNotStart { reason }) => Self::CouldNotStart { reason },
            Outcome::ProgramEnded(ProgramEnded {}) => Self::ProgramEnded,
        })
    }
}

fn time_to_send(time: Time) -> Timestamp {
    let nanos = time.as_nanosecond();
    Timestamp {
        seconds: nanos.div_euclid(NANOS) as i64,
        nanos: nanos.rem_euclid(NANOS) as i32,
    }
}

fn time_received(time: Timestamp) -> Result<Time, Unreadable> {
    let nanos = i128::from(time.nanos);
    let time = (0..NANOS)
        .contains(&nanos)
        .then(|| Time::from_nanosecond(i128::from(time.seconds) * NANOS + nanos).ok());
    needed(time.flatten(), "time")
}

impl From<link::VoiceEvent> for computer_voice::Event {
    fn from(event: link::VoiceEvent) -> Self {
        match event {
            link::VoiceEvent::Answer { sdp } => Self::Answer(VoiceAnswer { sdp }),
            link::VoiceEvent::Call {
                call,
                tool,
                arguments,
            } => Self::Call(VoiceCall {
                call,
                tool,
                arguments_json: arguments,
            }),
            link::VoiceEvent::Closed => Self::Closed(VoiceClosed {}),
        }
    }
}

impl TryFrom<computer_voice::Event> for link::VoiceEvent {
    type Error = Unreadable;

    fn try_from(event: computer_voice::Event) -> Result<Self, Unreadable> {
        use computer_voice::Event;

        Ok(match event {
            Event::Answer(VoiceAnswer { sdp }) => Self::Answer { sdp },
            Event::Call(asked) => Self::Call {
                call: number(asked.call, "call")?,
                tool: asked.tool,
                arguments: asked.arguments_json,
            },
            Event::Closed(VoiceClosed {}) => Self::Closed,
        })
    }
}

impl From<link::VoiceCommand> for server_voice::Command {
    fn from(command: link::VoiceCommand) -> Self {
        match command {
            link::VoiceCommand::Start { sdp } => Self::Start(VoiceStart { sdp }),
            link::VoiceCommand::Heartbeat => Self::Heartbeat(VoiceHeartbeat {}),
            link::VoiceCommand::Reply { call, text } => Self::Reply(VoiceReply { call, text }),
            link::VoiceCommand::End => Self::End(VoiceEnd {}),
        }
    }
}

impl TryFrom<server_voice::Command> for link::VoiceCommand {
    type Error = Unreadable;

    fn try_from(command: server_voice::Command) -> Result<Self, Unreadable> {
        use server_voice::Command;

        Ok(match command {
            Command::Start(VoiceStart { sdp }) => Self::Start { sdp },
            Command::Heartbeat(VoiceHeartbeat {}) => Self::Heartbeat,
            Command::Reply(VoiceReply { call, text }) => Self::Reply {
                call: number(call, "call")?,
                text,
            },
            Command::End(VoiceEnd {}) => Self::End,
        })
    }
}

impl From<link::Ask> for request::Ask {
    fn from(ask: link::Ask) -> Self {
        match ask {
            link::Ask::OpenSession {
                resume,
                model,
                effort,
                instructions,
                tools,
            } => Self::OpenSession(OpenSession {
                resume,
                model,
                effort,
                instructions,
                tools: tools.into(),
            }),
            link::Ask::Prompt {
                turn,
                session,
                text,
            } => Self::Prompt(Prompt {
                turn,
                session,
                text,
            }),
            link::Ask::Join { session, text } => Self::Join(Join { session, text }),
            link::Ask::Cancel { session } => Self::Cancel(Cancel { session }),
            link::Ask::Shorten { session } => Self::Shorten(Shorten { session }),
            link::Ask::CloseSession { session } => Self::CloseSession(CloseSession { session }),
            link::Ask::RemoveSessions { sessions } => {
                Self::RemoveSessions(RemoveSessions { sessions })
            }
        }
    }
}

impl TryFrom<request::Ask> for link::Ask {
    type Error = Unreadable;

    fn try_from(ask: request::Ask) -> Result<Self, Unreadable> {
        use request::Ask;

        Ok(match ask {
            Ask::OpenSession(open) => Self::OpenSession {
                resume: open.resume,
                model: open.model,
                effort: open.effort,
                instructions: open.instructions,
                tools: open.tools.try_into()?,
            },
            Ask::Prompt(Prompt {
                turn,
                session,
                text,
            }) => Self::Prompt {
                turn: number(turn, "turn")?,
                session,
                text,
            },
            Ask::Join(Join { session, text }) => Self::Join { session, text },
            Ask::Cancel(Cancel { session }) => Self::Cancel { session },
            Ask::Shorten(Shorten { session }) => Self::Shorten { session },
            Ask::CloseSession(CloseSession { session }) => Self::CloseSession { session },
            Ask::RemoveSessions(RemoveSessions { sessions }) => Self::RemoveSessions { sessions },
        })
    }
}
