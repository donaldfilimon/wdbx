fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto/wdbx.proto");
    tonic_prost_build::compile_protos("proto/wdbx.proto")?;
    Ok(())
}
