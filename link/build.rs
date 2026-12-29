use std::env;
use std::error::Error;
use std::fs;
use std::path::Path;

use prost::Message as _;

const HOLD_SECRETS: [&str; 2] = [
    ".tama.link.v1.ClaimComputer",
    ".tama.link.v1.ClaimedComputer",
];

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=proto");
    let schema = protox::compile(["tama/link/v1/computers.proto"], ["proto"])?;
    let descriptors = Path::new(&env::var("OUT_DIR")?).join("descriptors.bin");
    fs::write(descriptors, schema.encode_to_vec())?;
    prost_build::Config::new()
        .disable_comments(["."])
        .skip_debug(HOLD_SECRETS)
        .message_attribute(
            ".tama.link.v1.ClaimComputer",
            "#[derive(::prost_reflect::ReflectMessage)] \
             #[prost_reflect(descriptor_pool = \"DESCRIPTORS\", message_name = \"tama.link.v1.ClaimComputer\")]",
        )
        .compile_fds(schema)?;
    Ok(())
}
