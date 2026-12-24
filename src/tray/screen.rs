#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(target_os = "linux"))]
mod native;

#[cfg(target_os = "linux")]
pub use linux::{desktop_ended, missing, run};
#[cfg(not(target_os = "linux"))]
pub use native::{desktop_ended, missing, run};

use crate::menu::Menu;

pub enum Change {
    Menu(Menu),
    Message(String),
}
