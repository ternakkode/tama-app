use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 1;
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
pub const REMOVED_AT_ONCE_MAX: usize = 1000;
pub const PING_EVERY_SECONDS: u64 = 20;
pub const SILENT_AFTER_SECONDS: u64 = 60;
pub const TOOL_CALLS_AT_ONCE_MAX: usize = 16;
pub const TOOL_REPLY_SECONDS: u64 = 65 * 60;
pub const COMPUTER_NAME_MAX_CHARS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputerOs {
    Macos,
    Windows,
    Linux,
}

impl ComputerOs {
    pub fn name(self) -> &'static str {
        match self {
            ComputerOs::Macos => "macos",
            ComputerOs::Windows => "windows",
            ComputerOs::Linux => "linux",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Program {
    Claude,
    Codex,
    Grok,
}

impl Program {
    pub const ALL: [Program; 3] = [Program::Claude, Program::Codex, Program::Grok];

    pub fn name(self) -> &'static str {
        match self {
            Program::Claude => "claude",
            Program::Codex => "codex",
            Program::Grok => "grok",
        }
    }
}

impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromComputer {
    Hello {
        protocol: u32,
        app_version: String,
        programs: Vec<ProgramStatus>,
    },
    Programs {
        programs: Vec<ProgramStatus>,
    },
    Answer {
        request: u64,
        answer: Answer,
    },
    TurnEvent {
        turn: u64,
        event: Event,
    },
    TurnEnded {
        turn: u64,
        outcome: Outcome,
    },
    ToolRequest {
        call: u64,
        program: Program,
        session: String,
        body: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromServer {
    Welcome,
    Refused {
        reason: Refused,
    },
    Request {
        request: u64,
        program: Program,
        ask: Ask,
    },
    ToolReply {
        call: u64,
        status: u16,
        body: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refused {
    UpdateApp,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramStatus {
    pub program: Program,
    pub state: ProgramState,
    pub version: Option<String>,
    pub models: Vec<Model>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramState {
    NotInstalled,
    TooOld,
    SignedOut,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub name: String,
    pub label: String,
    pub description: String,
    pub efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ask {
    OpenSession {
        resume: Option<String>,
        model: String,
        effort: Option<String>,
        instructions: String,
        tools: Tools,
    },
    Prompt {
        turn: u64,
        session: String,
        text: String,
    },
    Join {
        session: String,
        text: String,
    },
    Cancel {
        session: String,
    },
    Shorten {
        session: String,
    },
    CloseSession {
        session: String,
    },
    RemoveSessions {
        sessions: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tools {
    Terbot,
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Answer {
    Done,
    Removed { left: Vec<String> },
    Opened { session: String },
    Joined { joined: bool },
    Shortened { context: Option<Context> },
    Failed { outcome: Outcome },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Alive,
    Text {
        text: String,
    },
    Thinking {
        text: String,
    },
    ToolStarted {
        call_id: String,
        name: String,
        owner: ToolOwner,
        arguments: serde_json::Value,
    },
    ToolArguments {
        call_id: String,
        arguments: serde_json::Value,
    },
    ToolFinished {
        call_id: String,
        name: String,
        ok: bool,
    },
    Refused {
        tool: String,
        request: String,
    },
    Usage {
        usage: Usage,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolOwner {
    Terbot,
    Provider,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub models: Vec<ModelUsage>,
    pub cost_usd: Option<f64>,
    pub context: Option<Context>,
    pub shortened: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelUsage {
    pub model: String,
    pub new_input: u64,
    pub reused_input: u64,
    pub stored_for_reuse: u64,
    pub output: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub used_tokens: u64,
    pub size_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Finished,
    Cancelled,
    UsageLimit { resets_at: Option<Timestamp> },
    SignInExpired,
    ProviderError { error: ErrorKind, detail: String },
    CouldNotStart { reason: String },
    ProgramEnded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Account,
    ModelNotFound,
    InvalidRequest,
    ConversationTooLong,
    ContentRefused,
    Unavailable,
    ForbiddenTool,
    Protocol,
    SessionBusy,
    Other,
}
