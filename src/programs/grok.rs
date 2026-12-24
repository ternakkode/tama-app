use std::collections::HashMap;
use std::path::Path;

use serde_json::{Value, json};
use terbot_agent_link::{Context, ErrorKind, Model, ModelUsage, Outcome, ToolOwner};

use super::driver::{
    Driver, Opened, Opening, Paragraphs, SUB_AGENT, Spent, Step, TOOL_SERVER, cannot_start,
    context, could_not_start, count, error_of_status, finished, no_such_session, provider_error,
    refused, shortened, snake_case, started, thinking,
};
use super::launch::Launch;
use super::process::{Children, Process};
use super::rpc::{Calls, Rpc};
use crate::folders::{create_private, delete, folders_in, write_private};
use crate::tool_server::{Pass, REPLY_LIMIT};

const SETTINGS: &str = r#"[cli]
auto_update = false
use_leader = false
[ui]
permission_mode = "ask"
cancel_subagents_on_turn_cancel = "always_stop"
[permission]
allow = ["MCPTool(terbot__*)"]
deny = ["Read(**)", "Read(/**)", "Read(~/**)", "Edit(**)", "Edit(/**)", "Edit(~/**)", "Write(**)", "Write(/**)", "Write(~/**)", "Bash", "Grep", "Glob", "WebFetch"]
[features]
ask_user_question = false
auto_wake = false
image_gen = false
lsp_tools = false
session_search = false
subagent_model_inheritance = true
title_refresh = false
turn_summary = false
workflows = false
[models]
subagent_rate_limit_max_attempts = 0
[memory]
enabled = false
"#;
const WITH_TOOLS: &str = "---
name: terbot
description: Answers with Terbot's tools.
tools: search_tool, use_tool, web_search, todo_write, Agent(terbot-helper)
permissionMode: dontAsk
mcpInheritance:
  named: [terbot]
---
";
const SUB_AGENT_PROFILE: &str = "---
name: terbot-helper
description: Works on one part of a task.
tools: search_tool, use_tool, web_search, todo_write
permissionMode: dontAsk
mcpInheritance:
  named: [terbot]
---
Do the task that you are given, and report what you found.
";
const OFFERED: [&str; 8] = [
    "search_tool",
    "use_tool",
    "web_search",
    "todo_write",
    START_SUB_AGENT,
    "get_command_or_subagent_output",
    "wait_commands_or_subagents",
    "kill_command_or_subagent",
];
const START_SUB_AGENT: &str = "spawn_subagent";
const SUB_AGENT_INPUT: [&str; 7] = [
    "variant",
    "description",
    "prompt",
    "subagent_type",
    "resume_from",
    "task_id",
    "run_in_background",
];
const START_IT_OTHERWISE: &str = "Not started. Start it again with run_in_background set to false, \
     and without cwd, isolation or any other option.";
const WITHOUT_TOOLS: &str = "---
name: terbot
description: Answers in text only.
tools: web_search
disallowedTools: web_search, search_tool, use_tool
permissionMode: dontAsk
mcpInheritance:
  named: []
---
";
const FOREIGN_SETTINGS: [&str; 6] = ["SKILLS", "RULES", "AGENTS", "MCPS", "HOOKS", "SESSIONS"];
const SHORTEN: &str = "/compact";
const RATE_LIMITED: i64 = -32003;
const SIGN_IN_NEEDED: i64 = -32000;

pub(super) async fn models(
    launch: &Launch,
    children: &Children,
) -> Result<Option<Vec<Model>>, Outcome> {
    let (rpc, hello) = start(launch, WITHOUT_TOOLS, children).await?;
    rpc.close().await;
    let models = hello["_meta"]["modelState"]["availableModels"].as_array();
    let models = models.into_iter().flatten().filter_map(model).collect();
    Ok(sign_in_method(&hello).map(|_| models))
}

pub(super) async fn open(
    launch: &Launch,
    opening: &Opening,
    tools: Option<&Pass>,
    children: &Children,
) -> Result<Opened, Outcome> {
    let profile = if tools.is_some() {
        WITH_TOOLS
    } else {
        WITHOUT_TOOLS
    };
    let (mut rpc, hello) = start(launch, profile, children).await?;
    let method = sign_in_method(&hello).ok_or(Outcome::SignInExpired)?;
    rpc.call("authenticate", json!({"methodId": method}))
        .await?;

    let servers: Vec<Value> = tools.into_iter().map(tool_server).collect();
    let mut params = json!({
        "cwd": launch.folders.work,
        "mcpServers": servers,
        "_meta": {"systemPromptOverride": opening.instructions},
    });
    let (session, answer) = match &opening.resume {
        Some(session) => {
            params["sessionId"] = json!(session);
            let answer = rpc.call("session/resume", params).await?;
            (session.clone(), answer)
        }
        None => {
            let answer = rpc.call("session/new", params).await?;
            let session = answer["sessionId"]
                .as_str()
                .ok_or_else(|| could_not_start("the program opened no session"))?;
            (session.to_owned(), answer)
        }
    };
    let choices = [
        ("model", Some(&opening.model)),
        ("reasoning_effort", opening.effort.as_ref()),
    ];
    for (option, wanted) in choices {
        if let Some(wanted) = wanted
            && current(&answer, option) != Some(wanted)
        {
            let choice = json!({"sessionId": session, "configId": option, "value": wanted});
            rpc.call("session/set_config_option", choice).await?;
        }
    }

    let available = answer["models"]["availableModels"]
        .as_array()
        .into_iter()
        .flatten();
    let size_tokens = available
        .filter(|model| model["modelId"] == opening.model.as_str())
        .map(|model| count(&model["_meta"]["totalContextTokens"]))
        .max()
        .unwrap_or(0);
    let (process, calls) = rpc.split();
    let driver = Grok {
        calls,
        session: session.clone(),
        model: opening.model.clone(),
        has_tools: tools.is_some(),
        tools_ready: tools.is_none(),
        held: None,
        prompt: None,
        shortening: false,
        tools: HashMap::new(),
        text: Paragraphs::default(),
        spent: Spent::default(),
        used_tokens: 0,
        size_tokens,
    };
    Ok(Opened {
        session,
        process,
        driver: Box::new(driver),
    })
}

pub(super) fn remove(settings: &Path, session: &str) -> anyhow::Result<()> {
    for folder in folders_in(&settings.join("sessions"))? {
        let own = folder.join(session);
        for sub_agent in folders_in(&own.join("subagents"))? {
            if let Some(sub_agent) = sub_agent.file_name() {
                delete(&folder.join(sub_agent))?;
            }
        }
        delete(&own)?;
    }
    Ok(())
}

pub(super) fn remove_shared(settings: &Path) -> anyhow::Result<()> {
    for folder in folders_in(&settings.join("sessions"))? {
        delete(&folder.join("prompt_history.jsonl"))?;
    }
    delete(&settings.join("logs"))
}

async fn start(
    launch: &Launch,
    profile: &str,
    children: &Children,
) -> Result<(Rpc, Value), Outcome> {
    let name = if profile == WITH_TOOLS {
        "with-tools.md"
    } else {
        "without-tools.md"
    };
    let file = launch.folders.own.join(name);
    write_settings(&launch.folders.settings)
        .and_then(|()| write_private(&file, profile.as_bytes()))
        .map_err(cannot_start)?;

    let mut command = launch.command();
    command
        .args([
            "--no-auto-update",
            "agent",
            "--no-leader",
            "--agent-profile",
        ])
        .arg(file)
        .arg("stdio")
        .env("GROK_MAX_RETRIES", "3")
        .env(
            "GROK_SUBAGENT_AWAIT_BUDGET_MS",
            REPLY_LIMIT.as_millis().to_string(),
        )
        .env("GROK_WORKFLOWS", "0")
        .env("GROK_MANAGED_MCPS_ENABLED", "0");
    for owner in ["CLAUDE", "CURSOR", "CODEX"] {
        for kind in FOREIGN_SETTINGS {
            command.env(format!("GROK_{owner}_{kind}_ENABLED"), "0");
        }
    }
    let process = Process::start(command, children).map_err(cannot_start)?;
    let mut rpc = Rpc::new(process, outcome_of);
    let hello = json!({
        "protocolVersion": 1,
        "clientCapabilities": {
            "fs": {"readTextFile": false, "writeTextFile": false},
            "terminal": false,
        },
        "clientInfo": {"name": "terbot", "version": env!("CARGO_PKG_VERSION")},
    });
    let answer = rpc.call("initialize", hello).await?;
    Ok((rpc, answer))
}

fn write_settings(folder: &Path) -> anyhow::Result<()> {
    let agents = folder.join("agents");
    create_private(&agents)?;
    write_private(&folder.join("config.toml"), SETTINGS.as_bytes())?;
    write_private(
        &agents.join("terbot-helper.md"),
        SUB_AGENT_PROFILE.as_bytes(),
    )
}

fn sign_in_method(hello: &Value) -> Option<&'static str> {
    let offered = hello["authMethods"].as_array()?;
    ["xai.api_key", "cached_token"]
        .into_iter()
        .find(|method| offered.iter().any(|offer| offer["id"] == *method))
}

fn tool_server(pass: &Pass) -> Value {
    json!({
        "type": "http",
        "name": TOOL_SERVER,
        "url": pass.address(),
        "headers": [{"name": "Authorization", "value": format!("Bearer {}", pass.token())}],
    })
}

fn current<'a>(session: &'a Value, option: &str) -> Option<&'a str> {
    let options = session["configOptions"].as_array()?;
    let found = options.iter().find(|entry| entry["id"] == option)?;
    found["currentValue"].as_str()
}

fn model(model: &Value) -> Option<Model> {
    let text = |name: &str| model[name].as_str().unwrap_or_default().to_owned();
    let facts = &model["_meta"];
    let efforts = facts["reasoningEfforts"].as_array().into_iter().flatten();
    let efforts = efforts
        .filter(|_| facts["supportsReasoningEffort"] == true)
        .filter_map(|effort| effort["id"].as_str());
    Some(Model {
        name: model["modelId"].as_str()?.to_owned(),
        label: text("name"),
        description: text("description"),
        efforts: efforts.map(str::to_owned).collect(),
    })
}

fn outcome_of(error: &Value) -> Outcome {
    match error["code"].as_i64() {
        Some(RATE_LIMITED) => return Outcome::UsageLimit { resets_at: None },
        Some(SIGN_IN_NEEDED) => return Outcome::SignInExpired,
        _ => {}
    }
    let data = &error["data"];
    if data["code"] == "FS_NOT_FOUND" {
        return no_such_session();
    }
    let detail = data["message"]
        .as_str()
        .or(data.as_str())
        .or(error["message"].as_str())
        .unwrap_or("the program refused");
    let lower = detail.to_lowercase();
    let too_long = [
        "maximum prompt length",
        "context_length_exceeded",
        "context window",
    ]
    .iter()
    .any(|words| lower.contains(words));
    let kind = match count(&data["http_status"]) {
        401 => return Outcome::SignInExpired,
        429 => return Outcome::UsageLimit { resets_at: None },
        _ if too_long => ErrorKind::ConversationTooLong,
        status => error_of_status(status),
    };
    provider_error(kind, detail)
}

struct Grok {
    calls: Calls,
    session: String,
    model: String,
    has_tools: bool,
    tools_ready: bool,
    held: Option<String>,
    prompt: Option<u64>,
    shortening: bool,
    tools: HashMap<String, String>,
    text: Paragraphs,
    spent: Spent,
    used_tokens: u64,
    size_tokens: u64,
}

impl Driver for Grok {
    fn prompt(&mut self, text: String) {
        self.shortening = false;
        self.tools.clear();
        self.text = Paragraphs::default();
        self.spent = Spent::default();
        if self.tools_ready {
            self.say(&text);
        } else {
            self.held = Some(text);
        }
    }

    fn join(&mut self, _text: String) -> Option<Step> {
        Some(Step::Joined(false))
    }

    fn cancel(&mut self) -> Option<Step> {
        if self.held.take().is_some() {
            return Some(self.end(Outcome::Cancelled));
        }
        self.calls
            .notify("session/cancel", json!({"sessionId": self.session}));
        None
    }

    fn shorten(&mut self) {
        self.prompt(SHORTEN.to_owned());
        self.shortening = true;
    }

    fn read(&mut self, mut message: Value) -> Vec<Step> {
        let params = message["params"].take();
        match (message["method"].as_str(), message["id"].is_null()) {
            (Some(method), true) => match method.trim_start_matches('_') {
                "session/update" | "x.ai/session_notification" | "x.ai/session/update" => {
                    let update = &params["update"];
                    match params["sessionId"].as_str() {
                        Some(session) if session != self.session => self.sub_agent_update(update),
                        _ => self.update(update, &params["_meta"]),
                    }
                }
                "x.ai/mcp_initialized" => {
                    self.stop_waiting_for_tools();
                    Vec::new()
                }
                _ => Vec::new(),
            },
            (Some(method), false) => self.answer_request(method, &message["id"], &params),
            (None, _) => self.answer(&message),
        }
    }

    fn stop_waiting_for_tools(&mut self) {
        self.tools_ready = true;
        if let Some(text) = self.held.take() {
            self.say(&text);
        }
    }
}

impl Grok {
    fn say(&mut self, text: &str) {
        let params = json!({
            "sessionId": self.session,
            "prompt": [{"type": "text", "text": text}],
        });
        self.prompt = Some(self.calls.call("session/prompt", params));
    }

    fn end(&mut self, outcome: Outcome) -> Step {
        self.prompt = None;
        if std::mem::take(&mut self.shortening) {
            return shortened(outcome, self.context());
        }
        Step::Ended(outcome)
    }

    fn context(&self) -> Option<Context> {
        context(self.used_tokens, self.size_tokens)
    }

    fn fill(&mut self, tokens: &Value) {
        if let Some(tokens) = tokens.as_u64().filter(|tokens| *tokens > 0) {
            self.used_tokens = tokens;
        }
    }

    fn answer(&mut self, message: &Value) -> Vec<Step> {
        if self.prompt.is_none() || message["id"].as_u64() != self.prompt {
            return Vec::new();
        }
        let result = &message["result"];
        self.fill(&result["_meta"]["totalTokens"]);
        let outcome = if message["error"].is_null() {
            match result["stopReason"].as_str().unwrap_or_default() {
                "end_turn" | "max_tokens" | "max_turn_requests" => Outcome::Finished,
                "cancelled" => Outcome::Cancelled,
                "refusal" => provider_error(ErrorKind::ContentRefused, "the model refused"),
                other => {
                    provider_error(ErrorKind::Protocol, format!("unknown stop reason {other}"))
                }
            }
        } else {
            outcome_of(&message["error"])
        };
        let usage = (!self.shortening).then(|| self.spent.take(self.context()));
        usage.into_iter().chain([self.end(outcome)]).collect()
    }

    fn update(&mut self, update: &Value, meta: &Value) -> Vec<Step> {
        if meta["isReplay"] == true {
            return Vec::new();
        }
        self.fill(&meta["totalTokens"]);
        match update["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" => {
                let text = update["content"]["text"].as_str().unwrap_or_default();
                self.text.text(text).into_iter().collect()
            }
            "agent_thought_chunk" => {
                self.text.broken();
                thinking(&update["content"]["text"]).into_iter().collect()
            }
            "auto_compact_completed" => {
                self.fill(&update["tokens_after"]);
                self.spent.shortened = Some(true);
                Vec::new()
            }
            kind => {
                if matches!(kind, "tool_call" | "tool_call_update") {
                    self.text.broken();
                }
                self.sub_agent_update(update)
            }
        }
    }

    fn sub_agent_update(&mut self, update: &Value) -> Vec<Step> {
        match update["sessionUpdate"].as_str().unwrap_or_default() {
            "tool_call_delta_chunk" => match update["name"].as_str() {
                Some(name) if !self.is_offered(name) => vec![Step::Forbidden(snake_case(name))],
                _ => Vec::new(),
            },
            "tool_call" | "tool_call_update" => self.tool_call(update),
            "response_completed" => {
                let usage = &update["usage"];
                self.spent.add(ModelUsage {
                    model: self.model.clone(),
                    new_input: count(&usage["input_tokens"]),
                    reused_input: count(&usage["cache_read_input_tokens"]),
                    stored_for_reuse: count(&usage["cache_creation_input_tokens"]),
                    output: count(&usage["output_tokens"]),
                });
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn is_offered(&self, name: &str) -> bool {
        self.has_tools && OFFERED.contains(&name)
    }

    fn tool<'a>(&self, update: &'a Value) -> Result<(&'a str, ToolOwner, &'a Value), Step> {
        let raw = update["_meta"]["x.ai/tool"]["name"]
            .as_str()
            .or(update["title"].as_str())
            .unwrap_or("a tool without a name");
        let input = &update["rawInput"];
        if !self.is_offered(raw) {
            return Err(Step::Forbidden(snake_case(raw)));
        }
        if raw == START_SUB_AGENT {
            return Ok((SUB_AGENT, ToolOwner::Provider, input));
        }
        if raw != "use_tool" {
            return Ok((raw, ToolOwner::Provider, input));
        }
        if !input["file"].is_null() || !input["tool_input_file"].is_null() {
            return Err(Step::Forbidden("read_file".to_owned()));
        }
        let called = input["tool_name"].as_str().unwrap_or_default();
        let ours = called
            .strip_prefix(TOOL_SERVER)
            .and_then(|rest| rest.strip_prefix("__"));
        match ours {
            Some(name) => Ok((name, ToolOwner::Terbot, &input["tool_input"])),
            None if called.contains("__") => Err(Step::Forbidden(snake_case(called))),
            None => Ok((raw, ToolOwner::Provider, input)),
        }
    }

    fn tool_call(&mut self, update: &Value) -> Vec<Step> {
        let id = update["toolCallId"].as_str().unwrap_or_default();
        let mut steps = Vec::new();
        if !self.tools.contains_key(id) {
            let (name, owner, arguments) = match self.tool(update) {
                Ok(tool) => tool,
                Err(forbidden) => return vec![forbidden],
            };
            steps.push(started(id, name, owner, arguments));
            self.tools.insert(id.to_owned(), name.to_owned());
        }
        let status = update["status"].as_str().unwrap_or_default();
        if matches!(status, "completed" | "failed")
            && let Some(name) = self.tools.get_mut(id).map(std::mem::take)
            && !name.is_empty()
        {
            steps.push(finished(id, name, status == "completed"));
        }
        steps
    }

    fn answer_request(&self, method: &str, id: &Value, params: &Value) -> Vec<Step> {
        if method != "session/request_permission" {
            self.calls.refuse(id);
            return vec![refused(method, params)];
        }
        let call = &params["toolCall"];
        let input = &call["rawInput"];
        let starts_sub_agent =
            self.has_tools && call["_meta"]["x.ai/tool"]["name"] == START_SUB_AGENT;
        let allowed = starts_sub_agent
            && input["run_in_background"] == false
            && input.as_object().is_some_and(|given| {
                given.iter().all(|(name, value)| {
                    value.is_null() || SUB_AGENT_INPUT.contains(&name.as_str())
                })
            });
        let kind = if allowed { "allow_once" } else { "reject_once" };
        let options = params["options"].as_array().into_iter().flatten();
        let option = options
            .filter(|option| option["kind"] == kind)
            .find_map(|option| option["optionId"].as_str());
        let mut answer = json!({"outcome": match option {
            Some(option) => json!({"outcome": "selected", "optionId": option}),
            None => json!({"outcome": "cancelled"}),
        }});
        if starts_sub_agent && !allowed {
            answer["_meta"] = json!({"followup_message": START_IT_OTHERWISE});
        }
        self.calls.answer(id, answer);
        if allowed {
            return Vec::new();
        }
        vec![refused(call["title"].as_str().unwrap_or("unknown"), input)]
    }
}
