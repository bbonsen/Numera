//! KaTeX for exported web pages (review SE-5): when `npm run vendor` has copied it into
//! `ui/vendor/katex`, it is built into the kernel (`katex_vendored`), so exported pages carry
//! it themselves. A build without it (a fresh clone) links to the same version on a CDN.

use std::path::Path;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(katex_vendored)");
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui");
    let katex = ui.join("vendor/katex");
    // watch the folder that exists, so a later `npm run vendor` is noticed
    let watch = if katex.exists() { katex.clone() } else { ui };
    println!("cargo:rerun-if-changed={}", watch.display());
    if katex.join("katex.min.js").exists() && katex.join("katex.min.css").exists() {
        println!("cargo:rustc-cfg=katex_vendored");
    }
}
