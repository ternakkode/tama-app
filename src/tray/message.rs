#[cfg(target_os = "linux")]
pub fn show(text: &str) {
    if let Err(error) = notify(text) {
        tracing::warn!(%error, text, "cannot show a message");
    }
}

#[cfg(target_os = "linux")]
fn notify(text: &str) -> zbus::Result<()> {
    use std::collections::HashMap;

    use zbus::zvariant::Value;

    const NEW: u32 = 0;
    const USUAL_TIME: i32 = -1;
    let actions: &[&str] = &[];
    let hints: HashMap<&str, Value> = HashMap::new();
    zbus::blocking::Connection::session()?.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "Terbot", NEW, "terbot", "Terbot", text, actions, hints, USUAL_TIME,
        ),
    )?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn show(text: &str) {
    rfd::MessageDialog::new()
        .set_title("Terbot")
        .set_description(text)
        .show();
}
