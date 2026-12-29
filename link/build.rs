use std::env;
use std::error::Error;
use std::fs;
use std::path::Path;

use protox::prost_reflect::{MessageDescriptor, ReflectMessage as _};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=proto");
    let mut compiler = protox::Compiler::new(["proto"])?;
    compiler
        .include_imports(true)
        .open_file("tama/link/v1/computers.proto")?;
    fs::write(
        Path::new(&env::var("OUT_DIR")?).join("descriptors.bin"),
        compiler.encode_file_descriptor_set(),
    )?;
    let messages = compiler.descriptor_pool();
    let with_secrets = messages.all_messages().filter(holds_secret);
    prost_build::Config::new()
        .disable_comments(["."])
        .skip_debug(with_secrets.map(|message| message.full_name().to_owned()))
        .message_attribute(
            ".tama.link.v1.ClaimComputer",
            "#[derive(::prost_reflect::ReflectMessage)] \
             #[prost_reflect(descriptor_pool = \"DESCRIPTORS\", message_name = \"tama.link.v1.ClaimComputer\")]",
        )
        .compile_fds(compiler.file_descriptor_set())?;
    Ok(())
}

fn holds_secret(message: &MessageDescriptor) -> bool {
    message.fields().any(|field| {
        let options = field.options();
        let redact = options.descriptor().get_field_by_name("debug_redact");
        redact.is_some_and(|redact| options.get_field(&redact).as_bool() == Some(true))
    })
}
