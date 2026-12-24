use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context as _;
use futures_util::StreamExt as _;
use process_wrap::tokio::{ChildWrapper, CommandWrap};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::ChildStdin;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::codec::{FramedRead, LinesCodec};
use tokio_util::sync::{CancellationToken, DropGuard};
use tokio_util::task::TaskTracker;

use crate::session::Replies;
use crate::tool_server::lock;

const LINE_MAX: usize = 16 * 1024 * 1024;
const MESSAGES_WAITING_MAX: usize = 256;
const COMPLAINT_MAX: usize = 4 * 1024;
const LEAVE_LIMIT: Duration = Duration::from_secs(3);
const COMPLAINT_LIMIT: Duration = Duration::from_millis(200);

#[derive(Clone, Default)]
pub(crate) struct Children {
    pub(crate) replies: Replies,
    tasks: TaskTracker,
    stop: CancellationToken,
}

impl Children {
    pub(crate) fn child(&self) -> Self {
        let child = Self {
            replies: self.replies.clone(),
            tasks: TaskTracker::new(),
            stop: self.stop.child_token(),
        };
        let theirs = child.clone();
        self.tasks.spawn(async move {
            theirs.stop.cancelled().await;
            theirs.stop().await;
        });
        child
    }

    pub(crate) fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        let stop = self.stop.clone();
        self.tasks.spawn(async move {
            tokio::select! {
                () = stop.cancelled() => {}
                () = work => {}
            }
        });
    }

    pub(crate) fn spawn_until_done(&self, work: impl Future<Output = ()> + Send + 'static) {
        self.tasks.spawn(work);
    }

    pub(crate) async fn stop(&self) {
        self.stop.cancel();
        self.tasks.close();
        self.tasks.wait().await;
    }
}

pub(crate) type Input = mpsc::UnboundedSender<Value>;

pub(crate) struct Process {
    input: Input,
    messages: mpsc::Receiver<Value>,
    complaint: Arc<Mutex<Vec<u8>>>,
    ended: CancellationToken,
    kill: DropGuard,
}

impl Process {
    pub(super) fn start(mut command: Command, children: &Children) -> anyhow::Result<Self> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = in_own_group(command)
            .spawn()
            .context("the program could not be started")?;
        let stdin = child.stdin().take().context("the program takes no input")?;
        let stdout = child.stdout().take().context("the program has no output")?;
        let stderr = child.stderr().take().context("the program has no errors")?;

        let kill = CancellationToken::new();
        let ended = CancellationToken::new();
        let (input, lines) = mpsc::unbounded_channel();
        let (sender, messages) = mpsc::channel(MESSAGES_WAITING_MAX);
        let complaint = Arc::new(Mutex::new(Vec::new()));

        let watched = watch(child, children.stop.clone(), kill.clone());
        children.tasks.spawn({
            let ended = ended.clone();
            async move {
                watched.await;
                ended.cancel();
            }
        });
        let writing = until(children.stop.clone(), write(stdin, lines));
        children.tasks.spawn(until(ended.clone(), writing));
        children
            .tasks
            .spawn(until(kill.clone(), read(stdout, sender)));
        children
            .tasks
            .spawn(until(kill.clone(), keep_end(stderr, complaint.clone())));
        Ok(Self {
            input,
            messages,
            complaint,
            ended,
            kill: kill.drop_guard(),
        })
    }

    pub(super) fn input(&self) -> Input {
        self.input.clone()
    }

    pub(super) fn write(&self, message: Value) {
        let _ = self.input.send(message);
    }

    pub(crate) async fn read(&mut self) -> Option<Value> {
        self.messages.recv().await
    }

    pub(super) async fn complaint(&self) -> String {
        let _ = timeout(COMPLAINT_LIMIT, self.ended.cancelled()).await;
        let bytes = lock(&self.complaint);
        String::from_utf8_lossy(&bytes).trim().to_owned()
    }

    pub(crate) async fn kill(self) {
        drop(self.kill);
        self.ended.cancelled().await;
    }

    pub(crate) async fn close(self) {
        let Self {
            input,
            mut messages,
            ended,
            kill,
            ..
        } = self;
        drop(input);
        let left = timeout(LEAVE_LIMIT, async {
            while messages.recv().await.is_some() {}
            ended.cancelled().await;
        });
        if left.await.is_err() {
            drop(kill);
            ended.cancelled().await;
        }
    }
}

pub(super) async fn printed(command: Command, children: &Children) -> Option<String> {
    let mut command = command;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = in_own_group(command).spawn().ok()?;
    let stdout = child.stdout().take()?;
    let kill = children.stop.child_token();
    let _kill = kill.clone().drop_guard();
    children
        .tasks
        .spawn(watch(child, CancellationToken::new(), kill));
    let mut text = String::new();
    stdout
        .take(COMPLAINT_MAX as u64)
        .read_to_string(&mut text)
        .await
        .ok()?;
    Some(text)
}

pub(crate) async fn finish(
    mut command: Command,
    children: &Children,
) -> anyhow::Result<ExitStatus> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = on_its_own(command)
        .spawn()
        .context("the program could not be started")?;
    let stop = children.stop.child_token();
    let _stop = stop.clone().drop_guard();
    let ended = children
        .tasks
        .spawn(watch(child, stop, CancellationToken::new()));
    ended.await?.context("cannot tell how the program ended")
}

fn in_own_group(command: Command) -> CommandWrap {
    let mut command = on_its_own(command);
    #[cfg(unix)]
    command.wrap(process_wrap::tokio::ProcessGroup::leader());
    #[cfg(windows)]
    command.wrap(process_wrap::tokio::JobObject);
    command
}

fn on_its_own(command: Command) -> CommandWrap {
    let mut command = CommandWrap::from(tokio::process::Command::from(command));
    command.wrap(process_wrap::tokio::KillOnDrop);
    #[cfg(target_os = "linux")]
    command.wrap(process_wrap::tokio::PropagateThreadDeath::default());
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.wrap(process_wrap::tokio::CreationFlags(CREATE_NO_WINDOW));
    }
    command
}

async fn watch(
    mut child: Box<dyn ChildWrapper>,
    stop: CancellationToken,
    kill: CancellationToken,
) -> Option<ExitStatus> {
    tokio::select! {
        () = kill.cancelled() => {}
        () = stop.cancelled() => ask_to_leave(child.as_mut(), &kill).await,
        _ = child.wait() => {}
    }
    let _ = child.start_kill();
    child
        .wait()
        .await
        .inspect_err(|error| tracing::warn!(%error, "cannot tell whether a program ended"))
        .ok()
}

async fn ask_to_leave(child: &mut dyn ChildWrapper, kill: &CancellationToken) {
    #[cfg(unix)]
    {
        const SIGTERM: i32 = 15;
        let _ = child.signal(SIGTERM);
    }
    tokio::select! {
        () = kill.cancelled() => {}
        _ = timeout(LEAVE_LIMIT, child.wait()) => {}
    }
}

async fn until(stop: CancellationToken, work: impl Future<Output = ()>) {
    tokio::select! {
        () = stop.cancelled() => {}
        () = work => {}
    }
}

async fn write(mut stdin: ChildStdin, mut lines: mpsc::UnboundedReceiver<Value>) {
    while let Some(line) = lines.recv().await {
        let line = format!("{line}\n");
        if stdin.write_all(line.as_bytes()).await.is_err() {
            return;
        }
    }
}

async fn read(stdout: impl AsyncRead + Unpin, messages: mpsc::Sender<Value>) {
    let mut lines = FramedRead::new(stdout, LinesCodec::new_with_max_length(LINE_MAX));
    while let Some(line) = lines.next().await {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                tracing::warn!(%error, "a program's output cannot be read");
                return;
            }
        };
        let Ok(message) = serde_json::from_str(&line) else {
            continue;
        };
        if messages.send(message).await.is_err() {
            return;
        }
    }
}

async fn keep_end(mut stderr: impl AsyncRead + Unpin, complaint: Arc<Mutex<Vec<u8>>>) {
    let mut piece = [0; 1024];
    while let Ok(length @ 1..) = stderr.read(&mut piece).await {
        let mut kept = lock(&complaint);
        kept.extend_from_slice(&piece[..length]);
        let extra = kept.len().saturating_sub(COMPLAINT_MAX);
        kept.drain(..extra);
    }
}
