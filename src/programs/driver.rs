use std::collections::BTreeMap;

use jiff::Timestamp;
use serde_json::Value;
use terbot_agent_link::{
    Context, ErrorKind, Event, ModelUsage, Outcome, ToolOwner, Usage as TurnUsage,
};

use super::process::Process;

pub(crate) const TOOL_SERVER: &str = "terbot";
pub(super) const SUB_AGENT: &str = "agent";

pub(crate) struct Opening {
    pub resume: Option<String>,
    pub model: String,
    pub effort: Option<String>,
    pub instructions: String,
}

pub(crate) struct Opened {
    pub session: String,
    pub process: Process,
    pub driver: Box<dyn Driver>,
}

pub(crate) enum Step {
    Event(Event),
    Ended(Outcome),
    Shortened(Result<Option<Context>, Outcome>),
    Joined(bool),
    Forbidden(String),
}

pub(crate) trait Driver: Send {
    fn prompt(&mut self, text: String);
    fn join(&mut self, text: String) -> Option<Step>;
    fn cancel(&mut self) -> Option<Step>;
    fn shorten(&mut self);
    fn read(&mut self, message: Value) -> Vec<Step>;
    fn stop_waiting_for_tools(&mut self) {}
}

#[derive(Default)]
pub(super) struct Paragraphs {
    ends_line: Option<bool>,
    broken: bool,
}

impl Paragraphs {
    pub(super) fn broken(&mut self) {
        self.broken = true;
    }

    pub(super) fn text(&mut self, text: &str) -> Option<Step> {
        if text.is_empty() {
            return None;
        }
        let run_together = self.broken && self.ends_line == Some(false) && !text.starts_with('\n');
        self.broken = false;
        self.ends_line = Some(text.ends_with('\n'));
        let text = if run_together {
            format!("\n\n{text}")
        } else {
            text.to_owned()
        };
        Some(Step::Event(Event::Text { text }))
    }
}

#[derive(Default)]
pub(super) struct Spent {
    models: BTreeMap<String, ModelUsage>,
    pub(super) cost_usd: Option<f64>,
    pub(super) shortened: Option<bool>,
}

impl Spent {
    pub(super) fn add(&mut self, usage: ModelUsage) {
        match self.models.get_mut(&usage.model) {
            Some(sum) => {
                sum.new_input += usage.new_input;
                sum.reused_input += usage.reused_input;
                sum.stored_for_reuse += usage.stored_for_reuse;
                sum.output += usage.output;
            }
            None => {
                self.models.insert(usage.model.clone(), usage);
            }
        }
    }

    pub(super) fn take(&mut self, context: Option<Context>) -> Step {
        let spent = std::mem::take(self);
        Step::Event(Event::Usage {
            usage: TurnUsage {
                models: spent.models.into_values().collect(),
                cost_usd: spent.cost_usd,
                context,
                shortened: spent.shortened,
            },
        })
    }
}

pub(super) fn started(call_id: &str, name: &str, owner: ToolOwner, arguments: &Value) -> Step {
    let arguments = if arguments.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        arguments.clone()
    };
    Step::Event(Event::ToolStarted {
        call_id: call_id.to_owned(),
        name: name.to_owned(),
        owner,
        arguments,
    })
}

pub(super) fn finished(call_id: &str, name: String, ok: bool) -> Step {
    Step::Event(Event::ToolFinished {
        call_id: call_id.to_owned(),
        name,
        ok,
    })
}

pub(super) fn thinking(text: &Value) -> Option<Step> {
    let text = text.as_str().filter(|text| !text.is_empty())?.to_owned();
    Some(Step::Event(Event::Thinking { text }))
}

pub(super) fn refused(tool: &str, request: &Value) -> Step {
    Step::Event(Event::Refused {
        tool: tool.to_owned(),
        request: request.to_string().chars().take(500).collect(),
    })
}

pub(super) fn context(used_tokens: u64, size_tokens: u64) -> Option<Context> {
    (used_tokens > 0 && size_tokens > 0).then_some(Context {
        used_tokens,
        size_tokens,
    })
}

pub(super) fn shortened(outcome: Outcome, context: Option<Context>) -> Step {
    Step::Shortened(match outcome {
        Outcome::Finished => Ok(context),
        other => Err(other),
    })
}

pub(crate) fn provider_error(error: ErrorKind, detail: impl Into<String>) -> Outcome {
    Outcome::ProviderError {
        error,
        detail: detail.into(),
    }
}

pub(super) fn no_such_session() -> Outcome {
    provider_error(ErrorKind::InvalidRequest, "the session does not exist")
}

pub(crate) fn could_not_start(reason: impl Into<String>) -> Outcome {
    Outcome::CouldNotStart {
        reason: reason.into(),
    }
}

pub(crate) fn cannot_start(error: anyhow::Error) -> Outcome {
    could_not_start(format!("{error:#}"))
}

pub(super) fn second(value: &Value) -> Option<Timestamp> {
    Timestamp::from_second(value.as_i64()?).ok()
}

pub(super) fn count(value: &Value) -> u64 {
    value.as_u64().unwrap_or(0)
}

pub(super) fn error_of_status(status: u64) -> ErrorKind {
    match status {
        402 | 403 => ErrorKind::Account,
        404 => ErrorKind::ModelNotFound,
        413 => ErrorKind::ConversationTooLong,
        400..500 => ErrorKind::InvalidRequest,
        500.. => ErrorKind::Unavailable,
        _ => ErrorKind::Other,
    }
}

pub(super) fn snake_case(name: &str) -> String {
    let mut snake = String::with_capacity(name.len());
    let mut after_lower = false;
    for c in name.chars() {
        if c.is_uppercase() && after_lower {
            snake.push('_');
        }
        after_lower = c.is_lowercase() || c.is_numeric();
        snake.extend(c.to_lowercase());
    }
    snake
}
