//! What each of the System Tests' four executables says it is, linked into
//! it on Windows in one resource file: the Xmip icon with its purpose's
//! badge, which the estate's `Sync-XmipEstate -Brand` makes and copies to
//! `src/icon`, and its version resource, its description `xmip-core-node`'s
//! `executable` (ADR-0053, amendment 2026-12-06). An image laid for one
//! instance is a hard link to one of the four, so it says the same
//! (`src/image.rs`; ADR-0053, amendment 2026-12-08).

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compile_processes()?;
    node::executable::linked(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        file::linked::icons("src/icon"),
        file::linked::link,
    )?;
    Ok(())
}

/// Compile designs on the build host. The live nodes only open compiled programs.
fn compile_processes() -> Result<(), Box<dyn std::error::Error>> {
    use process::DesignFormat;
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
    println!("cargo:rerun-if-changed=processes");
    println!("cargo:rerun-if-changed=src/icon");
    for entry in std::fs::read_dir("processes")? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "bpmn") {
            continue;
        }
        let design = std::fs::read_to_string(&path)?;
        let program = process_bpmn::Bpmn
            .compile(&design, &process::NoResources)
            .map_err(|why| format!("{}: {why:?}", path.display()))?;
        let file = out.join(entry.file_name()).with_extension("program");
        std::fs::write(file, process::form::written(&program))?;
    }
    Ok(())
}
