// The commands of this shell are declared as application permissions (`allow-<command>`), so the capability files decide which
// window may call each one (docs/milestones/M7-closing.md, Desktop: every new command has the narrowest permission). Without
// this manifest a command would be callable from any local page. `smoke_report` is in the manifest in every build, so its
// permission file is the same everywhere; only the smoke build reads capabilities/smoke.json, the one file that grants it. The
// production build reads capabilities/default.json alone, so it grants no command that it does not register (M7 verification).
const COMMANDS: &[&str] = &[
    "desktop_load",
    "server_set",
    "token_set",
    "token_clear",
    "tray_set_timer",
    "save_download",
    "smoke_report",
];

fn main() {
    // A custom capability pattern gets no watch on its folder from tauri-build, so the folder is watched here.
    println!("cargo:rerun-if-changed=capabilities");
    // `--features smoke` (scripts/desktop-smoke.sh, scripts/bundle.sh) is the only build that adds the smoke page's command.
    let capabilities = if std::env::var_os("CARGO_FEATURE_SMOKE").is_some() {
        "./capabilities/*.json"
    } else {
        "./capabilities/default.json"
    };
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS))
            .capabilities_path_pattern(capabilities),
    )
    .expect("the Tauri build script failed");
}
