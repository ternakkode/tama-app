use std::time::Duration;

use serde_json::{Value, json};
use terbot_agent_link::Outcome;
use tokio::time::timeout;

use super::driver::could_not_start;
use super::process::{Input, Process};

const ANSWER_LIMIT: Duration = Duration::from_secs(60);

pub(super) struct Rpc {
    process: Process,
    calls: Calls,
    outcome_of: fn(&Value) -> Outcome,
}

pub(super) struct Calls {
    input: Input,
    last: u64,
}

impl Calls {
    pub(super) fn call(&mut self, method: &str, params: Value) -> u64 {
        self.last += 1;
        self.write(json!({"id": self.last, "method": method, "params": params}));
        self.last
    }

    pub(super) fn notify(&self, method: &str, params: Value) {
        self.write(json!({"method": method, "params": params}));
    }

    pub(super) fn answer(&self, id: &Value, result: Value) {
        self.write(json!({"id": id, "result": result}));
    }

    pub(super) fn refuse(&self, id: &Value) {
        let error = json!({"code": -32601, "message": "not available here"});
        self.write(json!({"id": id, "error": error}));
    }

    fn write(&self, mut message: Value) {
        message["jsonrpc"] = json!("2.0");
        let _ = self.input.send(message);
    }
}

impl Rpc {
    pub(super) fn new(process: Process, outcome_of: fn(&Value) -> Outcome) -> Self {
        let calls = Calls {
            input: process.input(),
            last: 0,
        };
        Self {
            process,
            calls,
            outcome_of,
        }
    }

    pub(super) fn notify(&self, method: &str, params: Value) {
        self.calls.notify(method, params);
    }

    pub(super) async fn call(&mut self, method: &str, params: Value) -> Result<Value, Outcome> {
        let id = self.calls.call(method, params);
        let answer = timeout(ANSWER_LIMIT, async {
            while let Some(mut message) = self.process.read().await {
                if message["method"].is_string() {
                    if !message["id"].is_null() {
                        self.calls.refuse(&message["id"]);
                    }
                } else if message["id"] == id {
                    return Some(match message["error"].take() {
                        Value::Null => Ok(message["result"].take()),
                        error => Err((self.outcome_of)(&error)),
                    });
                }
            }
            None
        });
        match answer.await {
            Ok(Some(answer)) => answer,
            Ok(None) => {
                let complaint = self.process.complaint().await;
                Err(could_not_start(format!("the program ended: {complaint}")))
            }
            Err(_) => Err(could_not_start("the program did not answer")),
        }
    }

    pub(super) async fn close(self) {
        let Self { process, calls, .. } = self;
        drop(calls);
        process.close().await;
    }

    pub(super) fn split(self) -> (Process, Calls) {
        (self.process, self.calls)
    }
}
