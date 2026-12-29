use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=proto");
    let schema = protox::compile(["tama/link/v1/link.proto"], ["proto"])?;
    prost_build::Config::new()
        .disable_comments(["."])
        .compile_fds(schema)?;
    Ok(())
}
