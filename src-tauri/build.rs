/// Every command the webviews may invoke. Declaring them makes Tauri
/// generate an `allow-<command>` permission for each and deny any command a
/// window's capability does not grant (see `capabilities/`).
const COMMANDS: &[&str] = &[
    // The switcher overlays.
    "switcher_snapshot",
    "switcher_grid",
    "switcher_click",
    "update_thumbnails",
    "overlay_timing",
    // The Settings window.
    "get_settings",
    "set_setting",
    "reset_hotkeys",
    "set_hotkey_recording",
    "get_update_status",
    "check_for_updates",
    "install_update",
    "open_release_page",
];

/// The update server's key goes into the program (see `src/update/mod.rs`):
/// from the environment, or else from the git-ignored `.env`.
fn pass_update_key() {
    const NAME: &str = "WINDOW_SWITCHER_UPDATE_KEY";
    println!("cargo:rerun-if-env-changed={NAME}");
    if std::env::var_os(NAME).is_some() {
        return;
    }
    let Ok(text) = std::fs::read_to_string("../.env") else {
        println!("cargo:warning=no {NAME}: this build cannot check for updates");
        return;
    };
    println!("cargo:rerun-if-changed=../.env");
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix(NAME)?.strip_prefix('='));
    if let Some(value) = value {
        println!("cargo:rustc-env={NAME}={}", value.trim());
    }
}

fn main() {
    pass_update_key();
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
