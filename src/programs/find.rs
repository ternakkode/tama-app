use std::env;
use std::ffi::OsString;
use std::fs::Metadata;
use std::path::{Path, PathBuf};

use tama_agent_link::Program;

const ENDINGS: &[&str] = if cfg!(windows) {
    &["exe", "cmd"]
} else {
    &[""]
};

pub(super) fn find(program: Program) -> Option<PathBuf> {
    find_in(&folders(), program).map(|(file, _)| file)
}

pub(super) fn find_in(folders: &[PathBuf], program: Program) -> Option<(PathBuf, Metadata)> {
    folders.iter().find_map(|folder| {
        ENDINGS.iter().find_map(|ending| {
            let file = folder.join(program.name()).with_extension(ending);
            let facts = file.metadata().ok()?;
            is_program(&facts).then_some((file, facts))
        })
    })
}

pub(super) fn search_path(file: &Path) -> OsString {
    let own = file.parent().map(Path::to_path_buf);
    let mut all: Vec<PathBuf> = Vec::new();
    for folder in own.into_iter().chain(folders()) {
        if !all.contains(&folder) {
            all.push(folder);
        }
    }
    env::join_paths(all).unwrap_or_default()
}

pub(super) fn folders() -> Vec<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<PathBuf> = env::split_paths(&path)
        .filter(|folder| folder.is_absolute())
        .collect();
    let home = env::home_dir().filter(|home| home.is_absolute());
    if let Some(home) = &home {
        folders.extend(
            [
                ".local/bin",
                ".claude/local",
                ".grok/bin",
                ".npm-global/bin",
                ".bun/bin",
                ".volta/bin",
            ]
            .map(|folder| home.join(folder)),
        );
        folders.extend(node_versions(&home.join(".nvm/versions/node")));
    }
    if cfg!(windows) {
        folders.extend(env::var_os("APPDATA").map(|folder| PathBuf::from(folder).join("npm")));
    } else {
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    folders
}

fn node_versions(folder: &Path) -> Vec<PathBuf> {
    let mut versions: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let folder = entry.ok()?.path();
            let name = folder.file_name()?.to_str()?.trim_start_matches('v');
            let numbers = name.split('.').map(|number| number.parse().ok());
            Some((numbers.collect::<Option<_>>()?, folder.join("bin")))
        })
        .collect();
    versions.sort();
    versions.into_iter().rev().map(|(_, bin)| bin).collect()
}

#[cfg(unix)]
fn is_program(facts: &Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    facts.is_file() && facts.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_program(facts: &Metadata) -> bool {
    facts.is_file()
}
