use std::collections::VecDeque;
use std::time::Duration;

use serde_json::Value;
use terbot_agent_link::{Answer, ErrorKind, Event, FromComputer, Outcome};
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot, watch};
use tokio::time::{Instant, sleep_until, timeout};

use crate::desk::Outbox;
use crate::mask::mask;
use crate::programs::{Driver, Opened, Process, Step, provider_error};
use crate::tool_server::Pass;

pub(crate) const NOT_OPEN: &str = "the session is not open";

const IDLE_LIMIT: Duration = Duration::from_secs(10 * 60);
const CANCEL_LIMIT: Duration = Duration::from_secs(10);
const TOOLS_LIMIT: Duration = Duration::from_secs(15);
const ALIVE_EVERY: Duration = Duration::from_secs(5);

pub(crate) enum Order {
    Prompt {
        request: u64,
        turn: u64,
        text: String,
    },
    Join {
        request: u64,
        text: String,
    },
    Cancel {
        request: u64,
    },
    Shorten {
        request: u64,
    },
    Close {
        closed: oneshot::Sender<()>,
    },
}

#[derive(Clone)]
pub(crate) struct Session {
    orders: mpsc::UnboundedSender<Order>,
    idle_since: watch::Receiver<Option<Instant>>,
}

impl Session {
    pub(crate) fn start(
        opened: Opened,
        outbox: Outbox,
        pass: Option<Pass>,
        room: OwnedSemaphorePermit,
        replies: Replies,
        sign_in_refused: impl Fn() + Send + 'static,
    ) -> (Self, impl Future<Output = ()> + Send + 'static) {
        let (orders, received) = mpsc::unbounded_channel();
        let (idle, idle_since) = watch::channel(Some(Instant::now()));
        let running = Running {
            process: opened.process,
            work: Work {
                driver: opened.driver,
                outbox,
                sign_in_refused: Box::new(sign_in_refused),
                task: Task::None,
                joins: VecDeque::new(),
                idle,
                replies,
                replying: None,
                cancelled_at: None,
                tools_by: None,
                alive_at: None,
            },
        };
        let session = Self { orders, idle_since };
        (session, async move {
            running.run(received).await;
            drop((pass, room));
        })
    }

    pub(crate) fn give(&self, order: Order) -> Result<(), Order> {
        self.orders.send(order).map_err(|refused| refused.0)
    }

    pub(crate) fn is_open(&self) -> bool {
        !self.orders.is_closed()
    }

    pub(crate) fn idle_since(&self) -> Option<Instant> {
        *self.idle_since.borrow()
    }

    pub(crate) async fn close(&self) {
        let (closed, done) = oneshot::channel();
        if self.give(Order::Close { closed }).is_ok() {
            let _ = done.await;
        }
    }
}

struct Running {
    process: Process,
    work: Work,
}

struct Work {
    driver: Box<dyn Driver>,
    outbox: Outbox,
    sign_in_refused: Box<dyn Fn() + Send>,
    task: Task,
    joins: VecDeque<u64>,
    idle: watch::Sender<Option<Instant>>,
    replies: Replies,
    replying: Option<Reply>,
    cancelled_at: Option<Instant>,
    tools_by: Option<Instant>,
    alive_at: Option<Instant>,
}

#[derive(Clone, Default)]
pub(crate) struct Replies {
    running: watch::Sender<usize>,
}

struct Reply(Replies);

impl Replies {
    fn begin(&self) -> Reply {
        self.running.send_modify(|running| *running += 1);
        Reply(self.clone())
    }

    pub(crate) async fn none_for(&self, time: Duration) {
        let mut running = self.running.subscribe();
        loop {
            let _ = running.wait_for(|running| *running == 0).await;
            if timeout(time, running.changed()).await.is_err() {
                return;
            }
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.0.running.send_modify(|running| *running -= 1);
    }
}

enum Task {
    None,
    Turn(u64),
    Shortening(u64),
}

struct Leaving {
    outcome: Outcome,
    at_once: bool,
}

impl Leaving {
    fn cancelled(at_once: bool) -> Self {
        Self {
            outcome: Outcome::Cancelled,
            at_once,
        }
    }
}

impl Running {
    async fn run(mut self, mut orders: mpsc::UnboundedReceiver<Order>) {
        let mut closed = None;
        let Leaving { outcome, at_once } = loop {
            let leaving = tokio::select! {
                order = orders.recv() => match order {
                    None => Some(Leaving::cancelled(false)),
                    Some(Order::Close { closed: waiting }) => {
                        closed = Some(waiting);
                        Some(Leaving::cancelled(false))
                    }
                    Some(order) => {
                        self.work.take_order(order);
                        None
                    }
                },
                message = self.process.read() => match message {
                    None => Some(self.work.program_left()),
                    Some(message) => self.work.read(message),
                },
                () = sleep_until(self.work.deadline()) => self.work.late(),
            };
            if let Some(leaving) = leaving {
                break leaving;
            }
        };
        self.work.end(outcome);
        orders.close();
        let Self { process, work } = self;
        let Work { driver, outbox, .. } = work;
        drop(driver);
        while let Some(order) = orders.recv().await {
            refuse(order, &outbox);
        }
        if at_once {
            process.kill().await;
        } else {
            process.close().await;
        }
        if let Some(closed) = closed {
            let _ = closed.send(());
        }
    }
}

impl Work {
    fn deadline(&self) -> Instant {
        let idle = self.idle.borrow().map(|since| since + IDLE_LIMIT);
        let cancelled = self.cancelled_at.map(|at| at + CANCEL_LIMIT);
        [idle, cancelled, self.tools_by]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or_else(|| Instant::now() + IDLE_LIMIT)
    }

    fn late(&mut self) -> Option<Leaving> {
        let now = Instant::now();
        if self.tools_by.is_some_and(|by| by <= now) {
            self.tools_by = None;
            self.driver.stop_waiting_for_tools();
        }
        let stuck = self.cancelled_at.is_some_and(|at| at + CANCEL_LIMIT <= now);
        let idle = self
            .idle
            .borrow()
            .is_some_and(|since| since + IDLE_LIMIT <= now);
        (stuck || idle).then_some(Leaving::cancelled(stuck))
    }

    fn take_order(&mut self, order: Order) {
        let busy = !matches!(self.task, Task::None);
        match order {
            Order::Prompt { request, .. } | Order::Shorten { request } if busy => {
                self.outbox.fail(
                    request,
                    provider_error(ErrorKind::SessionBusy, "the session is still working"),
                );
            }
            Order::Prompt {
                request,
                turn,
                text,
            } => {
                self.outbox.answer(request, Answer::Done);
                self.begin(Task::Turn(turn));
                self.driver.prompt(text);
            }
            Order::Shorten { request } => {
                self.begin(Task::Shortening(request));
                self.driver.shorten();
            }
            Order::Join { request, text } => {
                if matches!(self.task, Task::Turn(_)) && self.cancelled_at.is_none() {
                    self.joins.push_back(request);
                    if let Some(step) = self.driver.join(text) {
                        self.take_step(step);
                    }
                } else {
                    self.outbox
                        .answer(request, Answer::Joined { joined: false });
                }
            }
            Order::Cancel { request } => {
                self.outbox.answer(request, Answer::Done);
                if busy && self.cancelled_at.is_none() {
                    self.cancelled_at = Some(Instant::now());
                    if let Some(step) = self.driver.cancel() {
                        self.take_step(step);
                    }
                }
            }
            Order::Close { .. } => {}
        }
    }

    fn begin(&mut self, task: Task) {
        self.task = task;
        self.cancelled_at = None;
        self.tools_by = Some(Instant::now() + TOOLS_LIMIT);
        self.alive_at = None;
        self.idle.send_replace(None);
        self.replying = Some(self.replies.begin());
    }

    fn read(&mut self, message: Value) -> Option<Leaving> {
        let steps = self.driver.read(message);
        if steps.is_empty() {
            self.show_life();
        }
        for step in steps {
            let leaving = self.take_step(step);
            if leaving.is_some() {
                return leaving;
            }
        }
        None
    }

    fn show_life(&mut self) {
        let recently = self
            .alive_at
            .is_some_and(|shown| shown.elapsed() < ALIVE_EVERY);
        if !recently && let Task::Turn(turn) = self.task {
            self.alive_at = Some(Instant::now());
            self.outbox.send(FromComputer::TurnEvent {
                turn,
                event: Event::Alive,
            });
        }
    }

    fn take_step(&mut self, step: Step) -> Option<Leaving> {
        match step {
            Step::Event(event) => {
                if let Task::Turn(turn) = self.task {
                    self.outbox.send(FromComputer::TurnEvent { turn, event });
                }
            }
            Step::Joined(joined) => {
                if let Some(request) = self.joins.pop_front() {
                    self.outbox.answer(request, Answer::Joined { joined });
                }
            }
            Step::Ended(outcome) => self.end(outcome),
            Step::Shortened(Err(outcome)) => self.end(outcome),
            Step::Shortened(Ok(context)) => {
                if let Task::Shortening(request) = self.task {
                    self.outbox.answer(request, Answer::Shortened { context });
                    self.task = Task::None;
                }
                self.end(Outcome::Finished);
            }
            Step::Forbidden(tool) => {
                tracing::error!(
                    tool = mask(&tool),
                    "a program used a tool that it may not use and is ended"
                );
                return Some(Leaving {
                    outcome: provider_error(
                        ErrorKind::ForbiddenTool,
                        format!("the program used {tool}"),
                    ),
                    at_once: true,
                });
            }
        }
        None
    }

    fn program_left(&self) -> Leaving {
        let outcome = if self.cancelled_at.is_some() {
            Outcome::Cancelled
        } else {
            Outcome::ProgramEnded
        };
        Leaving {
            outcome,
            at_once: false,
        }
    }

    fn end(&mut self, outcome: Outcome) {
        let refused = outcome == Outcome::SignInExpired;
        match std::mem::replace(&mut self.task, Task::None) {
            Task::None => {}
            Task::Turn(turn) => self.outbox.end_turn(turn, outcome),
            Task::Shortening(request) => self.outbox.fail(request, outcome),
        }
        for request in self.joins.drain(..) {
            self.outbox
                .answer(request, Answer::Joined { joined: false });
        }
        self.cancelled_at = None;
        self.tools_by = None;
        self.idle.send_replace(Some(Instant::now()));
        self.replying = None;
        if refused {
            (self.sign_in_refused)();
        }
    }
}

pub(crate) fn refuse(order: Order, outbox: &Outbox) {
    match order {
        Order::Prompt { request, .. } | Order::Shorten { request } => {
            outbox.fail(request, not_open());
        }
        Order::Join { request, .. } => outbox.answer(request, Answer::Joined { joined: false }),
        Order::Cancel { request } => outbox.answer(request, Answer::Done),
        Order::Close { closed } => drop(closed.send(())),
    }
}

fn not_open() -> Outcome {
    provider_error(ErrorKind::InvalidRequest, NOT_OPEN)
}
