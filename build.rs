//! What each of the System Tests' four executables says it is, linked into
//! it on Windows in one resource file: the Xmip icon with its purpose's
//! badge, which the estate's `Sync-XmipEstate -Brand` makes and copies to
//! `src/icon`, and its version resource, its description `xmip-core-node`'s
//! `executable` (ADR-0053, amendment 2026-12-06). An image laid for one
//! instance is a hard link to one of the four, so it says the same
//! (`src/image.rs`; ADR-0053, amendment 2026-12-08).

fn main() {
    if let Err(problem) = node::executable::linked(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        file::linked::icons("src/icon"),
        file::linked::link,
    ) {
        #[expect(
            clippy::panic,
            reason = "a build script fails the build by panicking: cargo shows the words and stops"
        )]
        {
            panic!("{problem}");
        }
    }
}
