use std::env;

use anyhow::Context as _;
use auto_launch::{AutoLaunch, AutoLaunchBuilder, MacOSLaunchMode, WindowsEnableMode};

pub fn is_on() -> bool {
    entry().is_ok_and(|entry| entry.is_enabled().unwrap_or(false))
}

pub fn turn(on: bool) -> anyhow::Result<()> {
    let entry = entry()?;
    if on {
        entry.enable()?
    } else {
        entry.disable()?
    }
    Ok(())
}

pub fn follow_this_file() {
    if is_on()
        && let Err(error) = turn(true)
    {
        tracing::warn!("the start at login may name an old file: {error:#}");
    }
}

fn entry() -> anyhow::Result<AutoLaunch> {
    let file = env::current_exe()?;
    let file = file.to_str().context("the app's folder has an odd name")?;
    Ok(AutoLaunchBuilder::new()
        .set_app_name("Terbot")
        .set_app_path(file)
        .set_args(&["--at-login"])
        .set_macos_launch_mode(MacOSLaunchMode::LaunchAgent)
        .set_bundle_identifiers(&["com.aerarie.terbot"])
        .set_windows_enable_mode(WindowsEnableMode::CurrentUser)
        .build()?)
}
