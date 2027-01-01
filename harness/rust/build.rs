// Canonical OpenHistogram (libcircllhist) compiled unchanged from the pinned
// vendor archive; bootstrap.py verifies every file against the archive.
fn main() {
    let source = "vendor/openhistogram/src";
    println!("cargo:rerun-if-changed={source}");
    cc::Build::new()
        .include(source)
        .file(format!("{source}/circllhist.c"))
        .file(format!("{source}/dcdflib.c"))
        .file(format!("{source}/ipmpar.c"))
        .define("NDEBUG", None)
        .opt_level(3)
        .compile("circllhist");
    println!("cargo:rustc-link-lib=m");
}
