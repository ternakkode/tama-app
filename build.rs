use std::env;

use minisign_verify::PublicKey;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=package/terbot.ico");
    println!("cargo::rerun-if-env-changed=TERBOT_UPDATES_KEY");
    let key = env::var("TERBOT_UPDATES_KEY").unwrap_or_default();
    if !key.is_empty() {
        PublicKey::from_base64(&key)?;
    }
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("package/terbot.ico")
        .set("ProductName", "Terbot")
        .set("FileDescription", "Terbot")
        .compile()?;
    Ok(())
}
