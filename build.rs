//! What each of the System Tests' four executables says it is, linked into
//! it on Windows in one resource file: the Xmip icon with its purpose's
//! badge, which the estate's `Sync-XmipEstate -Brand` makes and copies to
//! `src/icon`, and its version resource, its description `xmip-core-node`'s
//! `executable`. An image copied for one instance is given the words and
//! the icon that name it (`src/image.rs`; ADR-0053, amendment 2026-12-06).

fn main() {
    if let Err(problem) = node::executable::linked(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        file::linked::icons("src/icon"),
        file::linked::link,
    ) {
        panic!("{problem}");
    }
}
