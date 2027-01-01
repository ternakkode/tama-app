use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use jiff::Timestamp;
use serde_json::{Map, Value, json};
use tama_agent_link::{ErrorKind, Model, ModelUsage, Outcome, ToolOwner};
use uuid::Uuid;

use super::driver::{
    Driver, Opened, Opening, Paragraphs, SUB_AGENT, Spent, Step, TOOL_SERVER, cannot_start,
    context, could_not_start, count, error_of_status, finished, no_such_session, provider_error,
    refused, second, shortened, snake_case, started, thinking,
};
use super::launch::Launch;
use super::process::{Children, Input, Process};
use crate::folders::{delete, write_private};
use crate::tool_server::{Pass, REPLY_LIMIT};

const ADDRESS_VARIABLE: &str = "TAMA_TOOLS_ADDRESS";
const TOKEN_VARIABLE: &str = "TAMA_TOOLS_TOKEN";
const WEB_SEARCH: &str = "WebSearch";
const SUB_AGENT_TOOLS: [&str; 2] = ["Agent", "Task"];
const SUB_AGENT_INPUT: [&str; 5] = ["description", "prompt", "subagent_type", "model", "effort"];
const HELLO: &str = "hello";
const FILL: &str = "fill";
const SHORTEN: &str = "/compact";
const SIGN_IN_TRIES: u64 = 3;

pub(super) async fn models(
    launch: &Launch,
    children: &Children,
) -> Result<Option<Vec<Model>>, Outcome> {
    let (process, hello) = start(launch, &[], None, "", children).await?;
    process.close().await;
    let account = &hello["account"];
    let signed_in = ["email", "subscriptionType", "apiKeySource"]
        .iter()
        .any(|sign| account[sign].is_string())
        || account["tokenSource"]
            .as_str()
            .is_some_and(|source| source != "none");
    let models = hello["models"].as_array().into_iter().flatten();
    Ok(signed_in.then(|| models.filter_map(model).collect()))
}

pub(super) async fn open(
    launch: &Launch,
    opening: &Opening,
    tools: Option<&Pass>,
    children: &Children,
) -> Result<Opened, Outcome> {
    let session = opening
        .resume
        .clone()
        .unwrap_or_else(|| Uuid::now_v7().to_string());
    let which = if opening.resume.is_some() {
        "--resume"
    } else {
        "--session-id"
    };
    let mut arguments = vec![which, &session, "--model", &opening.model];
    if let Some(effort) = &opening.effort {
        arguments.extend(["--effort", effort]);
    }
    let (process, _) = start(launch, &arguments, tools, &opening.instructions, children).await?;
    let driver = Claude {
        input: process.input(),
        has_tools: tools.is_some(),
        running: HashSet::new(),
        shortening: false,
        outcome: None,
        overruled: None,
        error: None,
        limit_resets_at: None,
        message: String::new(),
        streamed: HashSet::new(),
        calls: HashMap::new(),
        text: Paragraphs::default(),
        spent: Spent::default(),
        used_tokens: 0,
        size_tokens: 0,
    };
    Ok(Opened {
        session,
        process,
        driver: Box::new(driver),
    })
}

pub(super) fn remove(projects: &[PathBuf], session: &str) -> anyhow::Result<()> {
    for project in projects {
        delete(&project.join(format!("{session}.jsonl")))?;
        delete(&project.join(session))?;
    }
    Ok(())
}

async fn start(
    launch: &Launch,
    arguments: &[&str],
    tools: Option<&Pass>,
    instructions: &str,
    children: &Children,
) -> Result<(Process, Value), Outcome> {
    let settings = launch.folders.own.join("settings.json");
    write_private(&settings, lockdown().to_string().as_bytes()).map_err(cannot_start)?;

    let mut command = launch.command();
    command
        .args([
            "-p",
            "--verbose",
            "--include-partial-messages",
            "--replay-user-messages",
        ])
        .args([
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
        ])
        .args(["--setting-sources", "", "--strict-mcp-config"])
        .args([
            "--permission-mode",
            "default",
            "--permission-prompt-tool",
            "stdio",
            "--system-prompt-snapshot",
            "off",
        ])
        .arg("--settings")
        .arg(settings)
        .args(arguments)
        .env("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1")
        .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")
        .env("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1")
        .env("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1")
        .env("CLAUDE_CODE_DISABLE_ENVIRONMENT_INFO", "1")
        .env("DISABLE_AUTOUPDATER", "1");
    if let Some(pass) = tools {
        let servers = launch.folders.own.join("tools.json");
        write_private(&servers, tool_servers().to_string().as_bytes()).map_err(cannot_start)?;
        let reply_limit = REPLY_LIMIT.as_millis().to_string();
        command
            .args(["--tools", &format!("{WEB_SEARCH},Agent")])
            .args([
                "--allowedTools",
                &format!("mcp__{TOOL_SERVER},{WEB_SEARCH}"),
            ])
            .arg("--mcp-config")
            .arg(servers)
            .env(ADDRESS_VARIABLE, pass.address())
            .env(TOKEN_VARIABLE, pass.token())
            .env("MCP_TOOL_TIMEOUT", &reply_limit)
            .env("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT", &reply_limit);
    } else {
        command.args(["--tools", ""]);
    }

    let mut process = Process::start(command, children).map_err(cannot_start)?;
    process.write(control(
        HELLO,
        json!({"subtype": "initialize", "systemPrompt": instructions}),
    ));
    while let Some(mut message) = process.read().await {
        if message["type"] == "control_response" && message["response"]["request_id"] == HELLO {
            return Ok((process, message["response"]["response"].take()));
        }
        if message["type"] == "result" && message.to_string().contains("No conversation found") {
            return Err(no_such_session());
        }
    }
    let complaint = process.complaint().await;
    Err(if complaint.contains("No conversation found") {
        no_such_session()
    } else {
        could_not_start(format!("the program ended: {complaint}"))
    })
}

fn lockdown() -> Value {
    json!({
        "disableAllHooks": true,
        "permissions": {
            "deny": ["Read", "Edit", "Write", "Bash", "Glob", "Grep", "WebFetch"],
            "ask": ["Agent"],
        },
    })
}

fn tool_servers() -> Value {
    json!({"mcpServers": {TOOL_SERVER: {
        "type": "http",
        "url": format!("${{{ADDRESS_VARIABLE}}}"),
        "headers": {"Authorization": format!("Bearer ${{{TOKEN_VARIABLE}}}")},
    }}})
}

fn control(id: &str, request: Value) -> Value {
    json!({"type": "control_request", "request_id": id, "request": request})
}

fn model(model: &Value) -> Option<Model> {
    let text = |name: &str| model[name].as_str().unwrap_or_default().to_owned();
    let efforts = model["supportedEffortLevels"]
        .as_array()
        .into_iter()
        .flatten();
    Some(Model {
        name: model["value"].as_str()?.to_owned(),
        label: text("displayName"),
        description: text("description"),
        efforts: efforts
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    })
}

struct Claude {
    input: Input,
    has_tools: bool,
    running: HashSet<String>,
    shortening: bool,
    outcome: Option<Outcome>,
    overruled: Option<Outcome>,
    error: Option<Failure>,
    limit_resets_at: Option<Timestamp>,
    message: String,
    streamed: HashSet<String>,
    calls: HashMap<String, String>,
    text: Paragraphs,
    spent: Spent,
    used_tokens: u64,
    size_tokens: u64,
}

struct Failure {
    kind: String,
    detail: String,
}

impl Driver for Claude {
    fn prompt(&mut self, text: String) {
        self.outcome = None;
        self.overruled = None;
        self.error = None;
        self.streamed.clear();
        self.calls.clear();
        self.text = Paragraphs::default();
        self.say(&text);
    }

    fn join(&mut self, text: String) -> Option<Step> {
        self.say(&text);
        Some(Step::Joined(true))
    }

    fn cancel(&mut self) -> Option<Step> {
        for uuid in &self.running {
            let cancel = json!({"subtype": "cancel_async_message", "message_uuid": uuid});
            self.write(control(&format!("cancel-{uuid}"), cancel));
        }
        self.write(control("interrupt", json!({"subtype": "interrupt"})));
        None
    }

    fn shorten(&mut self) {
        self.prompt(SHORTEN.to_owned());
        self.shortening = true;
        self.spent = Spent::default();
    }

    fn read(&mut self, message: Value) -> Vec<Step> {
        let from_sub_agent = message["parent_tool_use_id"].is_string();
        match message["type"].as_str().unwrap_or_default() {
            "stream_event" if from_sub_agent => Vec::new(),
            "stream_event" => self.stream_event(&message["event"]),
            "assistant" => self.assistant(&message),
            "user" => self.tool_results(&message["message"]["content"]),
            "system" => self.system(&message),
            "rate_limit_event" => {
                let limit = &message["rate_limit_info"];
                if limit["status"] == "rejected" {
                    self.limit_resets_at = second(&limit["resetsAt"]);
                }
                Vec::new()
            }
            "result" => {
                self.result(&message);
                Vec::new()
            }
            "command_lifecycle" => self.lifecycle(&message),
            "control_request" => self.answer_request(&message),
            "control_response" if message["response"]["request_id"] == FILL => {
                self.shortening = false;
                let fill = &message["response"]["response"];
                if self.size_tokens == 0 {
                    self.size_tokens = count(&fill["rawMaxTokens"]);
                }
                let context = context(count(&fill["totalTokens"]), self.size_tokens);
                vec![shortened(Outcome::Finished, context)]
            }
            _ => Vec::new(),
        }
    }
}

impl Claude {
    fn say(&mut self, text: &str) {
        let uuid = Uuid::now_v7().to_string();
        self.write(json!({
            "type": "user",
            "uuid": uuid,
            "message": {"role": "user", "content": [{"type": "text", "text": text}]},
        }));
        self.running.insert(uuid);
    }

    fn write(&self, message: Value) {
        let _ = self.input.send(message);
    }

    fn tool(&self, raw: &str) -> Result<(String, ToolOwner), Step> {
        let ours = raw
            .strip_prefix("mcp__")
            .and_then(|rest| rest.strip_prefix(TOOL_SERVER))
            .and_then(|rest| rest.strip_prefix("__"));
        match ours {
            Some(name) if self.has_tools => Ok((name.to_owned(), ToolOwner::Tama)),
            None if self.has_tools && raw == WEB_SEARCH => {
                Ok((snake_case(raw), ToolOwner::Provider))
            }
            None if self.has_tools && SUB_AGENT_TOOLS.contains(&raw) => {
                Ok((SUB_AGENT.to_owned(), ToolOwner::Provider))
            }
            _ => Err(Step::Forbidden(snake_case(raw))),
        }
    }

    fn stream_event(&mut self, event: &Value) -> Vec<Step> {
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                let message = &event["message"];
                self.message = message["id"].as_str().unwrap_or_default().to_owned();
                let usage = &message["usage"];
                self.used_tokens = count(&usage["input_tokens"])
                    + count(&usage["cache_read_input_tokens"])
                    + count(&usage["cache_creation_input_tokens"]);
                Vec::new()
            }
            "message_delta" => {
                self.used_tokens += count(&event["usage"]["output_tokens"]);
                Vec::new()
            }
            "content_block_start" => {
                self.text.broken();
                let block = &event["content_block"];
                let uses_tool = block["type"]
                    .as_str()
                    .is_some_and(|kind| kind.ends_with("tool_use"));
                let name = block["name"].as_str().unwrap_or("a tool without a name");
                match self.tool(name) {
                    Err(forbidden) if uses_tool => vec![forbidden],
                    _ => Vec::new(),
                }
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                if let Some(text) = delta["text"].as_str() {
                    if !self.streamed.contains(self.message.as_str()) {
                        self.streamed.insert(self.message.clone());
                    }
                    return self.text.text(text).into_iter().collect();
                }
                thinking(&delta["thinking"]).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn assistant(&mut self, message: &Value) -> Vec<Step> {
        let answer = &message["message"];
        let blocks = || answer["content"].as_array().into_iter().flatten();
        let from_sub_agent = message["parent_tool_use_id"].is_string();
        if let Some(kind) = message["error"].as_str() {
            if from_sub_agent {
                return Vec::new();
            }
            let texts: Vec<&str> = blocks()
                .filter_map(|block| block["text"].as_str())
                .collect();
            self.error = Some(Failure {
                kind: kind.to_owned(),
                detail: texts.join(" "),
            });
            return Vec::new();
        }
        let streamed = answer["id"]
            .as_str()
            .is_some_and(|id| self.streamed.contains(id));
        let mut steps = Vec::new();
        for block in blocks() {
            match block["type"].as_str().unwrap_or_default() {
                "text" if !streamed && !from_sub_agent => {
                    self.text.broken();
                    steps.extend(self.text.text(block["text"].as_str().unwrap_or_default()));
                }
                kind if kind.ends_with("tool_use") => {
                    let id = block["id"].as_str().unwrap_or_default();
                    let raw = block["name"].as_str().unwrap_or("a tool without a name");
                    match self.tool(raw) {
                        Ok((name, owner)) => {
                            steps.push(started(id, &name, owner, &block["input"]));
                            self.calls.insert(id.to_owned(), name);
                        }
                        Err(forbidden) => steps.push(forbidden),
                    }
                }
                _ => {}
            }
        }
        steps
    }

    fn tool_results(&mut self, content: &Value) -> Vec<Step> {
        let blocks = content.as_array().into_iter().flatten();
        blocks
            .filter(|block| block["type"] == "tool_result")
            .filter_map(|block| {
                let id = block["tool_use_id"].as_str()?;
                let name = self.calls.remove(id)?;
                Some(finished(id, name, block["is_error"] != true))
            })
            .collect()
    }

    fn system(&mut self, message: &Value) -> Vec<Step> {
        match message["subtype"].as_str().unwrap_or_default() {
            "init" => {
                let tools = message["tools"].as_array().into_iter().flatten();
                tools
                    .filter_map(|tool| self.tool(tool.as_str().unwrap_or_default()).err())
                    .collect()
            }
            "compact_boundary" => {
                self.spent.shortened = Some(true);
                Vec::new()
            }
            "status" if message["compact_result"].is_string() => {
                if message["compact_result"] != "success" {
                    self.spent.shortened = Some(false);
                }
                Vec::new()
            }
            "api_retry" => {
                let signed_out = message["error"] == "authentication_failed";
                if signed_out && count(&message["attempt"]) >= SIGN_IN_TRIES {
                    self.overruled = Some(Outcome::SignInExpired);
                    self.cancel();
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn result(&mut self, result: &Value) {
        let models = result["model_usage_since_last_result"].as_object();
        for (model, usage) in models.into_iter().flatten() {
            self.spent.add(ModelUsage {
                model: model.clone(),
                new_input: count(&usage["inputTokens"]),
                reused_input: count(&usage["cacheReadInputTokens"]),
                stored_for_reuse: count(&usage["cacheCreationInputTokens"]),
                output: count(&usage["outputTokens"]),
            });
            if let Some(cost) = usage["costUSD"].as_f64() {
                *self.spent.cost_usd.get_or_insert(0.0) += cost;
            }
            self.size_tokens = self.size_tokens.max(count(&usage["contextWindow"]));
        }
        self.outcome = Some(self.outcome_of(result));
    }

    fn outcome_of(&mut self, result: &Value) -> Outcome {
        let reason = result["terminal_reason"].as_str().unwrap_or_default();
        if reason.starts_with("aborted") {
            return Outcome::Cancelled;
        }
        let failed = result["is_error"] == true || result["subtype"] != "success";
        if !failed {
            return if result["stop_reason"] == "refusal" {
                provider_error(ErrorKind::ContentRefused, "the model refused")
            } else {
                Outcome::Finished
            };
        }
        let Failure { kind, detail } = self.error.take().unwrap_or_else(|| Failure {
            kind: String::new(),
            detail: match result["result"].as_str() {
                Some(text) => text.to_owned(),
                None => result["errors"].to_string(),
            },
        });
        let status = count(&result["api_error_status"]);
        let error = match kind.as_str() {
            "rate_limit" => {
                return Outcome::UsageLimit {
                    resets_at: self.limit_resets_at,
                };
            }
            "authentication_failed" | "oauth_org_not_allowed" => return Outcome::SignInExpired,
            _ if status == 401 => return Outcome::SignInExpired,
            _ if reason == "prompt_too_long" || status == 413 => ErrorKind::ConversationTooLong,
            "max_output_tokens" => ErrorKind::ConversationTooLong,
            "billing_error" | "account_on_hold" | "verification_required" => ErrorKind::Account,
            "model_not_found" => ErrorKind::ModelNotFound,
            "overloaded" | "server_error" => ErrorKind::Unavailable,
            "invalid_request" => ErrorKind::InvalidRequest,
            _ => error_of_status(status),
        };
        provider_error(error, detail)
    }

    fn lifecycle(&mut self, message: &Value) -> Vec<Step> {
        let ended = matches!(message["state"].as_str(), Some("completed" | "cancelled"));
        let uuid = message["command_uuid"].as_str().unwrap_or_default();
        if !ended || !self.running.remove(uuid) || !self.running.is_empty() {
            return Vec::new();
        }
        let outcome = self.outcome.take().unwrap_or(Outcome::Cancelled);
        let outcome = self.overruled.take().unwrap_or(outcome);
        if !self.shortening {
            let context = context(self.used_tokens, self.size_tokens);
            return vec![self.spent.take(context), Step::Ended(outcome)];
        }
        let spent = std::mem::take(&mut self.spent);
        if outcome == Outcome::Finished && spent.shortened == Some(true) {
            self.write(control(FILL, json!({"subtype": "get_context_usage"})));
            return Vec::new();
        }
        self.shortening = false;
        let outcome = match outcome {
            Outcome::Finished => provider_error(ErrorKind::Other, "it could not be shortened"),
            other => other,
        };
        vec![shortened(outcome, None)]
    }

    fn answer_request(&self, message: &Value) -> Vec<Step> {
        let request = &message["request"];
        let input = &request["input"];
        let tool = request["tool_name"].as_str();
        let starts_sub_agent =
            self.has_tools && tool.is_some_and(|tool| SUB_AGENT_TOOLS.contains(&tool));
        let answer = if starts_sub_agent {
            let given = input.as_object().into_iter().flatten();
            let kept: Map<String, Value> = given
                .filter(|(name, _)| SUB_AGENT_INPUT.contains(&name.as_str()))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            json!({"behavior": "allow", "updatedInput": kept})
        } else {
            json!({"behavior": "deny", "message": "not available here"})
        };
        self.write(json!({"type": "control_response", "response": {
            "subtype": "success",
            "request_id": message["request_id"],
            "response": answer,
        }}));
        if starts_sub_agent {
            return Vec::new();
        }
        let asked = tool.or(request["subtype"].as_str()).unwrap_or("unknown");
        vec![refused(asked, input)]
    }
}
