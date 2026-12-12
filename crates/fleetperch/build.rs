// Picks the folders that the binary embeds:
//
// - The dashboard (ui.rs). In the repo: `ui/dist` (built by `pnpm -C ui build`). From
//   crates.io: `ui-dist/` inside the crate, copied in by scripts/package-crate.sh. The folder
//   is created if missing, so the crate builds before the dashboard is built.
// - The OpenCode plugin (opencode_plugin.rs). In the repo: `integrations/opencode-plugin`.
//   From crates.io: `opencode-plugin/` inside the crate, copied in by the same script.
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

    let plugin = if manifest.join("../../integrations/opencode-plugin").exists() {
        manifest.join("../../integrations/opencode-plugin")
    } else {
        manifest.join("opencode-plugin")
    };
    let plugin = plugin.canonicalize().unwrap_or(plugin);
    println!(
        "cargo:rustc-env=FLEETPERCH_OPENCODE_PLUGIN={}",
        plugin.display()
    );
    println!("cargo:rerun-if-changed={}", plugin.display());
    println!("cargo:rerun-if-changed=build.rs");
}
