use std::env;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context as _, bail, ensure};
use minisign_verify::{PublicKey, Signature};
use reqwest::{Client, Response};
use semver::Version;
use tokio::sync::mpsc;
use tokio::time::sleep;

pub const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);
const CONNECT_LIMIT: Duration = Duration::from_secs(20);
const SILENT_LIMIT: Duration = Duration::from_secs(60);
const SIGNATURE_MAX: usize = 64 * 1024;
const PACKAGE_MAX: usize = 200 * 1024 * 1024;

const ADDRESS: &str = "https://github.com/ternakkode/tama-app/releases/latest/download";
const KEY: Option<&str> = option_env!("TAMA_UPDATES_KEY");
const SYSTEM: &str = if cfg!(target_os = "macos") {
    "macos"
} else {
    "windows"
};

struct Updates {
    key: PublicKey,
    client: Client,
    app: PathBuf,
    folder: PathBuf,
}

pub struct Update {
    app: PathBuf,
    old: PathBuf,
    new: PathBuf,
}

pub fn look_for_updates(first_wait: Duration) -> mpsc::Receiver<io::Result<Option<Update>>> {
    let (found, updates) = mpsc::channel(1);
    match Updates::of_this_app() {
        Ok(Some(updates)) => drop(tokio::spawn(updates.keep_looking(first_wait, found))),
        Ok(None) => {}
        Err(error) => tracing::warn!("this app cannot update itself: {error:#}"),
    }
    updates
}

pub fn is_misplaced() -> bool {
    let home = env::home_dir().map(|home| home.join("Applications"));
    bundle().is_some_and(|app| {
        !app.starts_with("/Applications") && !home.is_some_and(|home| app.starts_with(home))
    })
}

pub fn open(app: &Path) -> io::Result<()> {
    const AT_LOGIN: &str = "--at-login";
    if !cfg!(target_os = "macos") {
        return Command::new(app).arg(AT_LOGIN).spawn().map(drop);
    }
    let mut command = Command::new("open");
    let status = command
        .arg("-n")
        .arg(app)
        .args(["--args", AT_LOGIN])
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!("open ended with {status}")));
    }
    Ok(())
}

fn bundle() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let program = env::current_exe().ok()?;
    let app = program.ancestors().nth(3)?;
    app.extension()
        .is_some_and(|extension| extension == "app")
        .then(|| app.to_owned())
}

fn installed_program() -> Option<PathBuf> {
    let program = env::current_exe().ok()?;
    let is_installed = cfg!(windows) && program.with_file_name("Uninstall.exe").is_file();
    is_installed.then_some(program)
}

impl Updates {
    fn of_this_app() -> anyhow::Result<Option<Self>> {
        let Some(key) = KEY.filter(|key| !key.is_empty()) else {
            return Ok(None);
        };
        let Some(app) = bundle().or_else(installed_program) else {
            return Ok(None);
        };
        Ok(Some(Self {
            key: PublicKey::from_base64(key)?,
            client: Client::builder()
                .connect_timeout(CONNECT_LIMIT)
                .read_timeout(SILENT_LIMIT)
                .build()?,
            folder: app.with_file_name(".tama-update"),
            app,
        }))
    }

    async fn keep_looking(
        self,
        first_wait: Duration,
        found: mpsc::Sender<io::Result<Option<Update>>>,
    ) {
        let mut wait = first_wait;
        loop {
            self.clean();
            sleep(wait).await;
            wait = LOOK_EVERY;
            match self.look().await {
                Ok(update) => {
                    let is_ready = update.is_some();
                    let _ = found.send(Ok(update)).await;
                    if is_ready {
                        return;
                    }
                }
                Err(error) => {
                    tracing::warn!("the app is not updated: {error:#}");
                    if let Ok(error) = error.downcast::<io::Error>() {
                        let _ = found.send(Err(error)).await;
                    }
                }
            }
        }
    }

    async fn look(&self) -> anyhow::Result<Option<Update>> {
        self.clean();
        let mut answer = self.get(&format!("{SYSTEM}.minisig")).await?;
        let mut text = Vec::new();
        while let Some(chunk) = answer.chunk().await? {
            text.extend_from_slice(&chunk);
            ensure!(text.len() <= SIGNATURE_MAX, "the signature is too long");
        }
        let signature = Signature::decode(std::str::from_utf8(&text)?)?;
        let version = signed_version(signature.trusted_comment())?;
        if version <= Version::parse(env!("CARGO_PKG_VERSION"))? {
            return Ok(None);
        }

        fs::create_dir(&self.folder)?;
        let new = if cfg!(target_os = "macos") {
            let package = self.folder.join("package");
            self.download(&format!("Tama-{version}.tar.gz"), &signature, &package)
                .await?;
            unpack(&package, &self.folder).await?;
            self.folder.join("Tama.app")
        } else {
            let program = self.folder.join("new.exe");
            self.download(&format!("Tama-{version}.exe"), &signature, &program)
                .await?;
            program
        };
        tracing::info!(%version, "an update is ready");
        Ok(Some(Update {
            app: self.app.clone(),
            old: self.old(),
            new,
        }))
    }

    async fn download(&self, name: &str, signature: &Signature, into: &Path) -> anyhow::Result<()> {
        let mut answer = self.get(name).await?;
        let mut verifier = self.key.verify_stream(signature)?;
        let mut file = File::create_new(into)?;
        let mut length = 0;
        while let Some(chunk) = answer.chunk().await? {
            length += chunk.len();
            ensure!(length <= PACKAGE_MAX, "the package is too large");
            verifier.update(&chunk);
            file.write_all(&chunk)?;
        }
        verifier
            .finalize()
            .context("the package is not the one that was signed")?;
        file.sync_all()?;
        Ok(())
    }

    async fn get(&self, name: &str) -> reqwest::Result<Response> {
        let address = format!("{ADDRESS}/{name}");
        self.client.get(address).send().await?.error_for_status()
    }

    fn old(&self) -> PathBuf {
        self.folder.join("old")
    }

    fn clean(&self) {
        if !self.app.exists()
            && let Err(error) = fs::rename(self.old(), &self.app)
        {
            tracing::warn!(%error, "the app cannot be put back");
            return;
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Update {
    pub fn install(self) -> io::Result<PathBuf> {
        fs::rename(&self.app, &self.old)?;
        if let Err(error) = fs::rename(&self.new, &self.app) {
            fs::rename(&self.old, &self.app)?;
            return Err(error);
        }
        Ok(self.app)
    }
}

fn signed_version(comment: &str) -> anyhow::Result<Version> {
    match comment.split(' ').collect::<Vec<_>>()[..] {
        ["tama", SYSTEM, version] => Ok(Version::parse(version)?),
        _ => bail!("the signature is not for this app on this system"),
    }
}

async fn unpack(package: &Path, into: &Path) -> io::Result<()> {
    let mut command = tokio::process::Command::new("tar");
    command.arg("-xzf").arg(package).arg("-C").arg(into);
    let status = command.kill_on_drop(true).status().await?;
    if !status.success() {
        return Err(io::Error::other("the package cannot be unpacked"));
    }
    Ok(())
}
