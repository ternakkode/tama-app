use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use serde_json::{Map, Value, json};
use tama_agent_link::{Context, ErrorKind, Event, Model, ModelUsage, Outcome, ToolOwner};

use super::Removal;
use super::driver::{
    Driver, Opened, Opening, Paragraphs, SUB_AGENT, Spent, Step, TOOL_SERVER, cannot_start,
    context, could_not_start, count, error_of_status, finished, no_such_session, provider_error,
    refused, second, shortened, snake_case, started, thinking,
};
use super::launch::Launch;
use super::process::{Children, Process};
use super::rpc::{Calls, Rpc};
use crate::tool_server::{Pass, REPLY_LIMIT};

const FEATURES_OFF: [&str; 23] = [
    "apps",
    "browser_use",
    "browser_use_external",
    "code_mode_host",
    "computer_use",
    "defer_async_user_messaging",
    "goals",
    "hooks",
    "image_generation",
    "in_app_browser",
    "in_app_local_automation",
    "memories",
    "model_catalog_lookup",
    "plugins",
    "remote_plugin",
    "shell_snapshot",
    "shell_tool",
    "skill_mcp_dependency_install",
    "sleep_tool",
    "tool_suggest",
    "unified_exec",
    "view_image",
    "workspace_dependencies",
];
const RESOURCE_READERS: [&str; 3] = [
    "list_mcp_resources",
    "list_mcp_resource_templates",
    "read_mcp_resource",
];
const PAGES_MAX: usize = 10;

pub(super) async fn models(
    launch: &Launch,
    children: &Children,
) -> Result<Option<Vec<Model>>, Outcome> {
    let mut rpc = start(launch, children).await?;
    let account = rpc
        .call("account/read", json!({"refreshToken": false}))
        .await?;
    if account["account"].is_null() && account["requiresOpenaiAuth"] != false {
        return Ok(None);
    }
    let mut models = Vec::new();
    let mut cursor = Value::Null;
    for _ in 0..PAGES_MAX {
        let mut page = rpc.call("model/list", json!({"cursor": cursor})).await?;
        let shown = page["data"].as_array().into_iter().flatten();
        models.extend(
            shown
                .filter(|model| model["hidden"] != true)
                .filter_map(model),
        );
        cursor = page["nextCursor"].take();
        if cursor.is_null() {
            break;
        }
    }
    rpc.close().await;
    Ok(Some(models))
}

pub(super) async fn open(
    launch: &Launch,
    opening: &Opening,
    tools: Option<&Pass>,
    children: &Children,
) -> Result<Opened, Outcome> {
    let mut rpc = start(launch, children).await?;
    let config = config(
        opening.effort.as_deref(),
        tools,
        &tool_servers(&mut rpc).await?,
    );
    let mut params = json!({
        "model": opening.model,
        "cwd": launch.folders.work,
        "baseInstructions": opening.instructions,
        "approvalPolicy": "never",
        "sandbox": "read-only",
        "config": config,
    });
    let method = match (&opening.resume, tools) {
        (Some(_), None) => return Err(no_such_session()),
        (Some(session), Some(_)) => {
            params["threadId"] = json!(session);
            params["excludeTurns"] = json!(true);
            "thread/resume"
        }
        (None, Some(_)) => "thread/start",
        (None, None) => {
            params["developerInstructions"] = json!("Answer in text only.");
            params["ephemeral"] = json!(true);
            params["isolatedDynamicTools"] = json!(true);
            params["environments"] = json!([]);
            "thread/start"
        }
    };
    let answer = rpc.call(method, params).await?;
    if tools.is_none() && answer["isolatedDynamicTools"] != true {
        return Err(could_not_start(
            "the program's own tools cannot be switched off",
        ));
    }
    let session = answer["thread"]["id"]
        .as_str()
        .ok_or_else(|| could_not_start("the program opened no session"))?
        .to_owned();

    let (process, calls) = rpc.split();
    let driver = Codex {
        calls,
        session: session.clone(),
        model: opening.model.clone(),
        has_tools: tools.is_some(),
        asked: HashMap::new(),
        turn: None,
        stopping: false,
        shortening: false,
        failure: None,
        limit_resets_at: None,
        total_tokens: HashMap::new(),
        models: HashMap::new(),
        sub_agents: HashMap::new(),
        context: None,
        streamed: HashSet::new(),
        text: Paragraphs::default(),
        spent: Spent::default(),
    };
    Ok(Opened {
        session,
        process,
        driver: Box::new(driver),
    })
}

pub(super) async fn remove(
    launch: &Launch,
    sessions: &[String],
    children: &Children,
) -> Result<Removal, Outcome> {
    let mut rpc = start(launch, children).await?;
    let mut removal = Removal::default();
    for (index, session) in sessions.iter().enumerate() {
        let params = json!({"threadId": session});
        match rpc.call("thread/delete", params).await {
            Err(silent @ Outcome::CouldNotStart { .. }) => {
                removal.first_error.get_or_insert(silent);
                removal.left.extend_from_slice(&sessions[index..]);
                break;
            }
            Err(outcome) if outcome != no_such_session() => {
                removal.first_error.get_or_insert(outcome);
                removal.left.push(session.clone());
            }
            _ => {}
        }
    }
    rpc.close().await;
    Ok(removal)
}

pub(super) async fn start(launch: &Launch, children: &Children) -> Result<Rpc, Outcome> {
    let mut command = launch.command();
    command.arg("app-server");
    let process = Process::start(command, children).map_err(cannot_start)?;
    let mut rpc = Rpc::new(process, outcome_of_refusal);
    let hello = json!({
        "clientInfo": {
            "name": "tama",
            "title": "Tama",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "capabilities": {"experimentalApi": true},
    });
    rpc.call("initialize", hello).await?;
    rpc.notify("initialized", json!({}));
    Ok(rpc)
}

pub(super) async fn tool_servers(rpc: &mut Rpc) -> Result<Vec<String>, Outcome> {
    let answer = rpc
        .call("config/read", json!({"includeLayers": false}))
        .await?;
    let servers = answer["config"]["mcp_servers"].as_object();
    let names: Vec<String> = servers
        .into_iter()
        .flatten()
        .map(|(name, _)| name.clone())
        .collect();
    let plain = |name: &String| {
        name != TOOL_SERVER
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    if names.iter().all(plain) {
        Ok(names)
    } else {
        Err(could_not_start(
            "a tool server on this computer cannot be switched off",
        ))
    }
}

pub(super) fn config(
    effort: Option<&str>,
    tools: Option<&Pass>,
    other_servers: &[String],
) -> Value {
    let mut config = Map::new();
    let mut set = |name: String, value: Value| config.insert(name, value);
    for feature in FEATURES_OFF {
        set(format!("features.{feature}"), json!(false));
    }
    for server in other_servers {
        set(format!("mcp_servers.{server}.enabled"), json!(false));
    }
    for (name, value) in [
        ("skills.include_instructions", json!(false)),
        ("skills.bundled.enabled", json!(false)),
        (
            "tools.experimental_request_user_input",
            json!({"enabled": false}),
        ),
        ("project_doc_max_bytes", json!(0)),
        ("project_root_markers", json!([])),
        ("include_permissions_instructions", json!(false)),
        ("developer_instructions", json!("")),
        ("notify", json!([])),
        ("model_reasoning_summary", json!("auto")),
    ] {
        set(name.to_owned(), value);
    }
    let with_tools = tools.is_some();
    set("features.multi_agent".to_owned(), json!(with_tools));
    set("features.multi_agent_v2".to_owned(), json!(with_tools));
    set("agents.enabled".to_owned(), json!(with_tools));
    if let Some(effort) = effort {
        set("model_reasoning_effort".to_owned(), json!(effort));
    }
    match tools {
        Some(pass) => {
            set("web_search".to_owned(), json!("live"));
            let direct = format!("mcp__{TOOL_SERVER}");
            set(
                "features.code_mode".to_owned(),
                json!({"enabled": true, "direct_only_tool_namespaces": [direct]}),
            );
            set(format!("mcp_servers.{TOOL_SERVER}"), tool_server(pass));
        }
        None => {
            set("web_search".to_owned(), json!("disabled"));
        }
    }
    Value::Object(config)
}

fn parts(text: &str) -> Value {
    let parts = text.split_inclusive('$');
    parts
        .map(|part| json!({"type": "text", "text": part}))
        .collect()
}

fn tool_server(pass: &Pass) -> Value {
    json!({
        "url": pass.address(),
        "http_headers": {"Authorization": format!("Bearer {}", pass.token())},
        "default_tools_approval_mode": "approve",
        "tool_timeout_sec": REPLY_LIMIT.as_secs(),
        "omit_tools_from": ["deferred"],
    })
}

fn model(model: &Value) -> Option<Model> {
    let text = |name: &str| model[name].as_str().unwrap_or_default().to_owned();
    let efforts = model["supportedReasoningEfforts"]
        .as_array()
        .into_iter()
        .flatten();
    let efforts = efforts.filter_map(|effort| effort["reasoningEffort"].as_str());
    Some(Model {
        name: model["model"].as_str()?.to_owned(),
        label: text("displayName"),
        description: text("description"),
        efforts: efforts.map(str::to_owned).collect(),
    })
}

fn outcome_of_refusal(error: &Value) -> Outcome {
    let message = error["message"].as_str().unwrap_or("the program refused");
    if message.contains("no rollout found") || message.contains("thread not found") {
        return no_such_session();
    }
    provider_error(ErrorKind::Other, message)
}

enum Asked {
    Start,
    Join,
}

struct Codex {
    calls: Calls,
    session: String,
    model: String,
    has_tools: bool,
    asked: HashMap<u64, Asked>,
    turn: Option<String>,
    stopping: bool,
    shortening: bool,
    failure: Option<Outcome>,
    limit_resets_at: Option<Timestamp>,
    total_tokens: HashMap<String, u64>,
    models: HashMap<String, String>,
    sub_agents: HashMap<String, String>,
    context: Option<Context>,
    streamed: HashSet<String>,
    text: Paragraphs,
    spent: Spent,
}

impl Driver for Codex {
    fn prompt(&mut self, text: String) {
        let params = json!({
            "threadId": self.session,
            "environments": [],
            "input": parts(&text),
        });
        self.begin("turn/start", params);
    }

    fn join(&mut self, text: String) -> Option<Step> {
        let Some(turn) = &self.turn else {
            return Some(Step::Joined(false));
        };
        let params = json!({
            "threadId": self.session,
            "expectedTurnId": turn,
            "input": parts(&text),
        });
        let call = self.calls.call("turn/steer", params);
        self.asked.insert(call, Asked::Join);
        None
    }

    fn cancel(&mut self) -> Option<Step> {
        self.stopping = true;
        if let Some(turn) = self.turn.clone() {
            self.interrupt(&self.session.clone(), &turn);
        }
        None
    }

    fn shorten(&mut self) {
        self.begin("thread/compact/start", json!({"threadId": self.session}));
        self.shortening = true;
    }

    fn read(&mut self, mut message: Value) -> Vec<Step> {
        let params = message["params"].take();
        match (message["method"].as_str(), message["id"].is_null()) {
            (Some(method), true) => self.notification(method, &params),
            (Some(method), false) => vec![self.refuse(method, &message["id"], &params)],
            (None, _) => self.answer(&message),
        }
    }
}

impl Codex {
    fn begin(&mut self, method: &str, params: Value) {
        self.turn = None;
        self.stopping = false;
        self.shortening = false;
        self.failure = None;
        self.streamed.clear();
        self.text = Paragraphs::default();
        self.spent = Spent::default();
        let call = self.calls.call(method, params);
        self.asked.insert(call, Asked::Start);
    }

    fn answer(&mut self, message: &Value) -> Vec<Step> {
        let asked = message["id"].as_u64().and_then(|id| self.asked.remove(&id));
        let error = &message["error"];
        match asked {
            Some(Asked::Join) => vec![Step::Joined(error.is_null())],
            Some(Asked::Start) if !error.is_null() => self.end(outcome_of_refusal(error)),
            Some(Asked::Start) | None => Vec::new(),
        }
    }

    fn notification(&mut self, method: &str, params: &Value) -> Vec<Step> {
        let thread = params["threadId"].as_str().unwrap_or_default();
        if method == "thread/tokenUsage/updated" {
            self.count_tokens(thread, &params["tokenUsage"]);
            return Vec::new();
        }
        if !thread.is_empty() && thread != self.session {
            return self.sub_agent(thread, method, params);
        }
        match method {
            "turn/started" => {
                self.turn = params["turn"]["id"].as_str().map(str::to_owned);
                if self.stopping {
                    self.cancel();
                }
                Vec::new()
            }
            "item/started" | "item/completed" => {
                let item = &params["item"];
                if matches!(item["type"].as_str(), Some("webSearch" | "mcpToolCall")) {
                    self.text.broken();
                }
                self.item(item, method == "item/completed")
            }
            "item/agentMessage/delta" => {
                let item = params["itemId"].as_str().unwrap_or_default();
                if !self.streamed.contains(item) {
                    self.streamed.insert(item.to_owned());
                    self.text.broken();
                }
                let text = params["delta"].as_str().unwrap_or_default();
                self.text.text(text).into_iter().collect()
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                self.text.broken();
                thinking(&params["delta"]).into_iter().collect()
            }
            "account/rateLimits/updated" => {
                let limits = &params["rateLimits"];
                self.limit_resets_at = ["primary", "secondary"]
                    .iter()
                    .map(|window| &limits[window])
                    .filter(|window| {
                        window["usedPercent"]
                            .as_f64()
                            .is_some_and(|used| used >= 100.0)
                    })
                    .filter_map(|window| second(&window["resetsAt"]))
                    .max();
                Vec::new()
            }
            "error" if params["willRetry"] != true => {
                self.failure = Some(self.outcome_of(&params["error"]));
                Vec::new()
            }
            "turn/completed" => self.completed(&params["turn"]),
            _ => Vec::new(),
        }
    }

    fn sub_agent(&mut self, thread: &str, method: &str, params: &Value) -> Vec<Step> {
        let turn = &params["turn"];
        match method {
            "turn/started" => {
                let id = turn["id"].as_str().unwrap_or_default().to_owned();
                if self.turn.is_none() {
                    self.interrupt(thread, &id);
                    return Vec::new();
                }
                let call = started(&id, SUB_AGENT, ToolOwner::Provider, &Value::Null);
                self.sub_agents.insert(thread.to_owned(), id);
                vec![call]
            }
            "turn/completed" => {
                let ok = turn["status"] == "completed";
                let ended = self.sub_agents.remove(thread);
                ended
                    .map(|id| finished(&id, SUB_AGENT.to_owned(), ok))
                    .into_iter()
                    .collect()
            }
            "item/started" | "item/completed" => {
                let item = &params["item"];
                match item["type"].as_str() {
                    Some("agentMessage" | "contextCompaction") => Vec::new(),
                    _ => self.item(item, method == "item/completed"),
                }
            }
            _ => Vec::new(),
        }
    }

    fn interrupt(&mut self, thread: &str, turn: &str) {
        let params = json!({"threadId": thread, "turnId": turn});
        self.calls.call("turn/interrupt", params);
    }

    fn completed(&mut self, turn: &Value) -> Vec<Step> {
        if turn["id"].as_str() != self.turn.as_deref() {
            return Vec::new();
        }
        let outcome = match turn["status"].as_str() {
            Some("completed") => Outcome::Finished,
            Some("interrupted") => Outcome::Cancelled,
            _ if turn["error"].is_object() => self.outcome_of(&turn["error"]),
            _ => self
                .failure
                .take()
                .unwrap_or_else(|| provider_error(ErrorKind::Other, "the turn failed")),
        };
        self.end(outcome)
    }

    fn end(&mut self, outcome: Outcome) -> Vec<Step> {
        self.turn = None;
        let mut steps = Vec::new();
        for (thread, turn) in std::mem::take(&mut self.sub_agents) {
            self.interrupt(&thread, &turn);
            steps.push(finished(&turn, SUB_AGENT.to_owned(), false));
        }
        if self.shortening {
            self.shortening = false;
            return vec![shortened(outcome, self.context)];
        }
        steps.extend([self.spent.take(self.context), Step::Ended(outcome)]);
        steps
    }

    fn item(&mut self, item: &Value, completed: bool) -> Vec<Step> {
        let kind = item["type"].as_str().unwrap_or("an unknown tool");
        let id = item["id"].as_str().unwrap_or_default();
        match kind {
            "agentMessage" => {
                if completed && self.streamed.insert(id.to_owned()) {
                    self.text.broken();
                    let text = item["text"].as_str().unwrap_or_default();
                    return self.text.text(text).into_iter().collect();
                }
                Vec::new()
            }
            "collabAgentToolCall" | "subAgentActivity" if self.has_tools => {
                if let Some(model) = item["model"].as_str().filter(|model| !model.is_empty()) {
                    let threads = item["receiverThreadIds"].as_array().into_iter().flatten();
                    for thread in threads.chain([&item["agentThreadId"]]) {
                        if let Some(thread) = thread.as_str() {
                            self.models.insert(thread.to_owned(), model.to_owned());
                        }
                    }
                }
                Vec::new()
            }
            "userMessage" | "reasoning" | "plan" | "functionCallOutput" | "sleep" => Vec::new(),
            "contextCompaction" => {
                if completed && !self.shortening {
                    self.spent.shortened = Some(true);
                }
                Vec::new()
            }
            "webSearch" if self.has_tools => {
                let name = snake_case(kind);
                if !completed {
                    return vec![started(id, &name, ToolOwner::Provider, &Value::Null)];
                }
                let query = item["query"].as_str().filter(|query| !query.is_empty());
                let arguments = query.map(|query| {
                    Step::Event(Event::ToolArguments {
                        call_id: id.to_owned(),
                        arguments: json!({"query": query}),
                    })
                });
                arguments
                    .into_iter()
                    .chain([finished(id, name, true)])
                    .collect()
            }
            "mcpToolCall" if self.has_tools => {
                let name = item["tool"].as_str().unwrap_or_default().to_owned();
                let owner = match item["server"].as_str() {
                    Some(TOOL_SERVER) => ToolOwner::Tama,
                    Some("codex") if RESOURCE_READERS.contains(&name.as_str()) => {
                        ToolOwner::Provider
                    }
                    _ => return vec![Step::Forbidden(name)],
                };
                vec![if completed {
                    finished(id, name, item["status"] == "completed")
                } else {
                    started(id, &name, owner, &item["arguments"])
                }]
            }
            _ => vec![Step::Forbidden(snake_case(kind))],
        }
    }

    fn count_tokens(&mut self, thread: &str, usage: &Value) {
        let last = &usage["last"];
        if thread == self.session {
            self.context = context(
                count(&last["totalTokens"]),
                count(&usage["modelContextWindow"]),
            );
        }
        let total_tokens = count(&usage["total"]["totalTokens"]);
        let counted = self.total_tokens.insert(thread.to_owned(), total_tokens);
        if counted.unwrap_or(0) == total_tokens {
            return;
        }
        let reused_input = count(&last["cachedInputTokens"]);
        let stored_for_reuse = count(&last["cacheWriteInputTokens"]);
        self.spent.add(ModelUsage {
            model: self.models.get(thread).unwrap_or(&self.model).clone(),
            new_input: count(&last["inputTokens"]).saturating_sub(reused_input + stored_for_reuse),
            reused_input,
            stored_for_reuse,
            output: count(&last["outputTokens"]),
        });
    }

    fn outcome_of(&self, error: &Value) -> Outcome {
        let info = &error["codexErrorInfo"];
        let name = info
            .as_str()
            .or_else(|| info.as_object()?.keys().next().map(String::as_str))
            .unwrap_or_default();
        let kind = match name {
            "usageLimitExceeded" | "rateLimitExceeded" => {
                return Outcome::UsageLimit {
                    resets_at: self.limit_resets_at,
                };
            }
            "unauthorized" => return Outcome::SignInExpired,
            "contextWindowExceeded" => ErrorKind::ConversationTooLong,
            "sessionBudgetExceeded"
            | "apiKeySpendLimitExceeded"
            | "projectSpendLimitExceeded"
            | "organizationSpendLimitExceeded"
            | "gatewaySpendLimitExceeded" => ErrorKind::Account,
            "modelNotFound" => ErrorKind::ModelNotFound,
            "cyberPolicy" | "bioPolicy" | "misalignmentPolicyViolation" => {
                ErrorKind::ContentRefused
            }
            "badRequest" => ErrorKind::InvalidRequest,
            "serverOverloaded"
            | "internalServerError"
            | "flexUnavailable"
            | "policyCapacityUnavailable" => ErrorKind::Unavailable,
            _ => match count(&info[name]["httpStatusCode"]) {
                401 => return Outcome::SignInExpired,
                429 => {
                    return Outcome::UsageLimit {
                        resets_at: self.limit_resets_at,
                    };
                }
                0 if info.is_object() => ErrorKind::Unavailable,
                status => error_of_status(status),
            },
        };
        let message = error["message"].as_str().unwrap_or("the turn failed");
        provider_error(kind, message)
    }

    fn refuse(&self, method: &str, id: &Value, params: &Value) -> Step {
        match method {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                self.calls.answer(id, json!({"decision": "decline"}));
            }
            "applyPatchApproval" | "execCommandApproval" => {
                self.calls.answer(id, json!({"decision": "denied"}));
            }
            "mcpServer/elicitation/request" => {
                self.calls
                    .answer(id, json!({"action": "decline", "content": null}));
            }
            _ => self.calls.refuse(id),
        }
        refused(method, params)
    }
}
