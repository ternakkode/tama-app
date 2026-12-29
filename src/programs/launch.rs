use std::env;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context as _;
use tama_agent_link::Program;

use super::find::{find, search_path};
use crate::folders::{Folders, ProgramFolders};

const PASSED_ON: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "TZ",
    "TMPDIR",
    "TEMP",
    "TMP",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERNAME",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
];

const PASSED_ON_TO_SIGN_IN: &[&str] = &[
    "TERM",
    "COLORTERM",
    "BROWSER",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "XDG_CURRENT_DESKTOP",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_DATA_DIRS",
    "XDG_DATA_HOME",
    "XDG_CONFIG_DIRS",
    "XDG_CONFIG_HOME",
    "XDG_SESSION_TYPE",
    "KDE_FULL_SESSION",
    "KDE_SESSION_VERSION",
    "SSH_CONNECTION",
];

#[derive(Debug, Clone)]
pub(crate) struct Launch {
    pub program: Program,
    pub file: PathBuf,
    pub folders: ProgramFolders,
}

impl Launch {
    pub(crate) fn of(program: Program, folders: &Folders) -> anyhow::Result<Self> {
        Self::installed(program, folders)?.context("the program is not installed")
    }

    pub(super) fn installed(program: Program, folders: &Folders) -> anyhow::Result<Option<Self>> {
        let Some(file) = find(program) else {
            return Ok(None);
        };
        Ok(Some(Self {
            program,
            file,
            folders: folders.program(program)?,
        }))
    }

    pub(super) fn command(&self) -> Command {
        let mut command = self.bare();
        pass_on(&mut command, PASSED_ON);
        if self.program != Program::Claude {
            command
                .env("HOME", &self.folders.home)
                .env("USERPROFILE", &self.folders.home);
        }
        let mut direct = env::var("NO_PROXY")
            .or_else(|_| env::var("no_proxy"))
            .unwrap_or_default();
        if !direct.is_empty() {
            direct.push(',');
        }
        direct.push_str("127.0.0.1");
        command.env("NO_PROXY", &direct).env("no_proxy", &direct);
        command
    }

    pub(crate) fn sign_in(&self) -> Command {
        let mut command = self.bare();
        pass_on(&mut command, PASSED_ON);
        pass_on(&mut command, PASSED_ON_TO_SIGN_IN);
        match self.program {
            Program::Claude => command.args(["auth", "login"]),
            Program::Codex | Program::Grok => command.arg("login"),
        };
        command
    }

    pub(crate) fn sign_in_by_browser(&self) -> Command {
        let mut command = self.sign_in();
        if self.program == Program::Grok {
            command.arg("--oauth");
        }
        command
    }

    fn bare(&self) -> Command {
        let settings = match self.program {
            Program::Claude => "CLAUDE_CONFIG_DIR",
            Program::Codex => "CODEX_HOME",
            Program::Grok => "GROK_HOME",
        };
        let mut command = Command::new(&self.file);
        command
            .current_dir(&self.folders.work)
            .env_clear()
            .env("PATH", search_path(&self.file))
            .env(settings, &self.folders.settings)
            .env("GIT_CEILING_DIRECTORIES", &self.folders.own);
        command
    }
}

fn pass_on(command: &mut Command, names: &[&str]) {
    for (name, value) in env::vars_os() {
        if name.to_str().is_some_and(|name| is_passed(name, names)) {
            command.env(&name, OsStr::new(&value));
        }
    }
}

fn is_passed(name: &str, names: &[&str]) -> bool {
    let name = name.to_ascii_uppercase();
    names.contains(&name.as_str()) || name.starts_with("LC_")
}
