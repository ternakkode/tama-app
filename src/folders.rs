use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use serde::{Deserialize, Serialize};
use tama_agent_link::Program;
use url::Url;
use uuid::Uuid;

use crate::mask::{Secret, mask};

const SIGN_INS: [&str; 3] = [".claude.json", ".credentials.json", "auth.json"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Connection {
    pub server: Url,
    pub computer_id: Uuid,
    pub token: Secret,
}

#[derive(Debug, Clone)]
pub(crate) struct Folders {
    root: PathBuf,
}

#[derive(Debug, Clone)]
pub(crate) struct ProgramFolders {
    pub own: PathBuf,
    pub settings: PathBuf,
    pub home: PathBuf,
    pub work: PathBuf,
}

pub fn default_root() -> anyhow::Result<PathBuf> {
    let root = if cfg!(windows) {
        named_folder("LOCALAPPDATA").map(|folder| folder.join("Tama Agent"))
    } else if cfg!(target_os = "macos") {
        named_folder("HOME").map(|home| home.join("Library/Application Support/Tama Agent"))
    } else {
        named_folder("XDG_DATA_HOME")
            .or_else(|| named_folder("HOME").map(|home| home.join(".local/share")))
            .map(|folder| folder.join("tama-agent"))
    };
    root.context("cannot tell where this user's folders are")
}

fn named_folder(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

impl Folders {
    pub(crate) fn open(root: PathBuf) -> anyhow::Result<Self> {
        create_private(&root)?;
        Ok(Self { root })
    }

    pub(crate) fn connection(&self) -> anyhow::Result<Option<Connection>> {
        let path = self.connection_file();
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(anyhow::Error::from),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
        .map_err(|error| {
            anyhow::Error::msg(mask(&format!("cannot read {}: {error}", path.display())))
        })
    }

    pub(crate) fn save_connection(&self, connection: &Connection) -> anyhow::Result<()> {
        write_private(&self.connection_file(), &serde_json::to_vec(connection)?)
    }

    pub(crate) fn forget_connection(&self, connection: &Connection) -> anyhow::Result<()> {
        let saved = self.connection()?;
        if saved.is_none_or(|saved| saved.computer_id != connection.computer_id) {
            return Ok(());
        }
        delete(&self.connection_file())
    }

    pub(crate) fn lock_running(&self) -> anyhow::Result<Option<File>> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false);
        let file = options.open(self.root.join("running.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error).context("cannot lock the app's folder"),
        }
    }

    pub(crate) fn program(&self, program: Program) -> anyhow::Result<ProgramFolders> {
        let own = self.program_folder(program);
        let folders = ProgramFolders {
            settings: own.join("settings"),
            home: own.join("home"),
            work: own.join("work"),
            own,
        };
        for folder in [&folders.settings, &folders.home, &folders.work] {
            create_private(folder)?;
        }
        Ok(folders)
    }

    pub(crate) fn keep_sessions_only_of(&self, computer: Uuid) {
        let owner = self.root.join("sessions-of");
        let computer = computer.to_string();
        if fs::read(&owner).is_ok_and(|saved| saved == computer.as_bytes()) {
            return;
        }
        let deleted = Program::ALL.map(|program| self.program(program)?.delete_sessions());
        let done = deleted
            .into_iter()
            .collect::<anyhow::Result<()>>()
            .and_then(|()| write_private(&owner, computer.as_bytes()));
        if let Err(error) = done {
            tracing::warn!(
                error = mask(&format!("{error:#}")),
                "session files of an earlier connection stay until the next one"
            );
        }
    }

    pub(crate) fn sign_in_mark(&self, program: Program) -> PathBuf {
        self.program_folder(program).join("signed-in")
    }

    pub(crate) fn refusal_mark(&self, program: Program) -> PathBuf {
        self.program_folder(program).join("sign-in-refused")
    }

    fn program_folder(&self, program: Program) -> PathBuf {
        self.root.join("programs").join(program.name())
    }

    pub(crate) fn approval_files(&self) -> Vec<PathBuf> {
        let name = format!("tama-connect-{}.html", Uuid::now_v7());
        let home = named_folder("HOME").filter(|_| cfg!(target_os = "linux"));
        home.iter()
            .chain([&self.root])
            .map(|folder| folder.join(&name))
            .collect()
    }

    fn connection_file(&self) -> PathBuf {
        self.root.join("connection.json")
    }
}

impl ProgramFolders {
    pub(crate) fn empty(&self) -> anyhow::Result<()> {
        for folder in [&self.home, &self.work] {
            fs::remove_dir_all(folder)
                .with_context(|| format!("cannot empty {}", folder.display()))?;
            create_private(folder)?;
        }
        Ok(())
    }

    fn delete_sessions(&self) -> anyhow::Result<()> {
        let mut deleted = Ok(());
        for path in entries(&self.settings)? {
            let is_sign_in = path
                .file_name()
                .is_some_and(|name| SIGN_INS.iter().any(|sign_in| name == *sign_in));
            if !is_sign_in {
                deleted = deleted.and(delete(&path));
            }
        }
        deleted
    }
}

pub(crate) fn delete(path: &Path) -> anyhow::Result<()> {
    let deleted = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match deleted {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("cannot delete {}", path.display()))
        }
        _ => Ok(()),
    }
}

pub(crate) fn folders_in(folder: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut paths = entries(folder)?;
    paths.retain(|path| path.is_dir());
    Ok(paths)
}

fn entries(folder: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let listed = match fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        listed => listed.and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect()
        }),
    };
    listed.with_context(|| format!("cannot read {}", folder.display()))
}

pub(crate) fn create_private(folder: &Path) -> anyhow::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(folder)
        .with_context(|| format!("cannot create {}", folder.display()))?;
    #[cfg(unix)]
    fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .with_context(|| format!("cannot restrict {}", folder.display()))?;
    Ok(())
}

pub(crate) fn write_private(path: &Path, content: &[u8]) -> anyhow::Result<()> {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        bail!("{} is not a file name", path.display());
    };
    let temporary = path.with_file_name(format!("{name}.{}", Uuid::now_v7()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&temporary)
        .and_then(|mut file| file.write_all(content))
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written.with_context(|| format!("cannot write {}", path.display()))
}
