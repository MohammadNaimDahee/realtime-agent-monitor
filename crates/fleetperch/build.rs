// Picks the dashboard folder that ui.rs embeds and makes sure it exists, so the
// crate builds before the dashboard is built.
//
// - In the repo: `ui/dist` (built by `pnpm -C ui build`).
// - From crates.io: `ui-dist/` inside the crate, copied in by scripts/package-crate.sh.
use std::path::Path;

fn main() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let packaged = manifest.join("ui-dist");
    let workspace = manifest.join("../../ui/dist");
    // In the repo the live ui/dist always wins, so a leftover ui-dist/ never goes stale.
    let dist = if manifest.join("../../ui").exists() {
        workspace
    } else {
        packaged
    };
    if !dist.exists() {
        let _ = std::fs::create_dir_all(&dist);
    }
    let dist = dist.canonicalize().unwrap_or(dist);
    println!("cargo:rustc-env=FLEETPERCH_UI_DIST={}", dist.display());
    println!("cargo:rerun-if-changed={}", dist.display());
    println!("cargo:rerun-if-changed=build.rs");
}
