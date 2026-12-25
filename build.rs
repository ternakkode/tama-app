use std::env;

use minisign_verify::PublicKey;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=package/tama.ico");
    println!("cargo::rerun-if-env-changed=TAMA_UPDATES_KEY");
    let key = env::var("TAMA_UPDATES_KEY").unwrap_or_default();
    if !key.is_empty() {
        PublicKey::from_base64(&key)?;
    }
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("package/tama.ico")
        .set("ProductName", "Tama")
        .set("FileDescription", "Tama")
        .compile()?;
    Ok(())
}
