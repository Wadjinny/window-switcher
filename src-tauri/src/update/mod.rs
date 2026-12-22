//! Updates from release-gate (`updates.navu.uk`), which hands out this
//! repository's GitHub releases to copies built with its key.
//!
//! Checks the latest release shortly after startup and every 6 hours (unless
//! turned off in Settings), or when asked. A newer one is announced once per
//! version with a Windows notification, an "Update to …" tray item and the
//! Settings window's Updates section.
//!
//! The app is installed for the whole PC, in Program Files, which only an
//! administrator may change. So installing downloads the release's installer
//! (published by the release workflow), checks the digest the server gave for
//! it and the project's signature (see `signature.rs`), starts the installer elevated (through the UAC prompt, unless the
//! app is elevated already) and exits. The installer replaces the files in
//! the same folder and starts the new version, not elevated.

mod http;
mod signature;
mod toast;

use std::{
    env,
    fs::{self, File, OpenOptions},
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::{
    core::{w, PCWSTR},
    Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
    Win32::{Storage::FileSystem::FILE_SHARE_READ, UI::Shell::ShellExecuteW},
};

use crate::{
    elevation::{run_elevated, RelaunchError, OPEN_SETTINGS_FLAG},
    show_error_message,
    startup::is_installed,
    tray::refresh_tray_menu,
};

/// Everything the update server has for this app, and nothing else.
const SERVER_PREFIX: &str = "https://updates.navu.uk/v1/apps/window-switcher/";
/// The app's key for the update server, set when building (see `build.rs`).
/// It only allows reading releases. Without it there are no updates.
const UPDATE_KEY: Option<&str> = option_env!("WINDOW_SWITCHER_UPDATE_KEY");
/// The releases on the project's own repository, for the user to read.
const RELEASES_PAGE_PREFIX: &str = "https://github.com/Wadjinny/window-switcher/releases/";
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(20);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// Sent to the Settings window whenever the status changes.
pub(crate) const STATUS_EVENT: &str = "update:status";

/// `true` while automatic checks are on (`check_for_updates` in config.json).
pub(crate) static AUTO_CHECK: AtomicBool = AtomicBool::new(true);

/// A version as `(major, minor, patch)`.
type Version = (u64, u64, u64);

/// `0.3.1` or `v0.3.1`. Pre-releases (`v0.4.0-beta`) and anything else are
/// `None`: only plain releases are offered.
fn parse_version(text: &str) -> Option<Version> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut next = || parts.next()?.parse::<u64>().ok();
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

fn current_version() -> Version {
    parse_version(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

/// The parts of a GitHub release this app uses.
#[derive(Clone, Debug, PartialEq)]
struct Release {
    version: Version,
    /// `0.3.1`, for display.
    name: String,
    page: String,
    setup_url: String,
    signature_url: String,
    sha256: [u8; 32],
}

/// Downloads from the update server.
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let key = UPDATE_KEY
        .filter(|key| !key.is_empty())
        .ok_or("this copy was built without an update key")?;
    http::get(url, key)
}

/// Reads the update server's answer. The release must carry the installer
/// the release workflow publishes, `Window-Switcher-<tag>-x64-setup.exe`,
/// with its digest and its `.sig`.
fn parse_release(json: &serde_json::Value) -> Result<Release, String> {
    let tag = json["tag"].as_str().ok_or("the release has no tag")?;
    let version = parse_version(tag).ok_or_else(|| format!("unexpected release tag {tag:?}"))?;
    let setup_name = format!("Window-Switcher-{tag}-x64-setup.exe");
    let file = |name: &str| {
        json["files"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|file| file["name"].as_str() == Some(name))
            .ok_or_else(|| format!("release {tag} has no {name}"))
    };
    // The key is sent there, so it must be the update server.
    let url = |file: &serde_json::Value| {
        file["url"]
            .as_str()
            .filter(|url| url.starts_with(SERVER_PREFIX))
            .map(str::to_string)
            .ok_or("the update server gave an unexpected address")
    };
    let setup = file(&setup_name)?;
    Ok(Release {
        version,
        name: format!("{}.{}.{}", version.0, version.1, version.2),
        page: format!("{RELEASES_PAGE_PREFIX}tag/{tag}"),
        setup_url: url(setup)?,
        signature_url: url(file(&format!("{setup_name}.sig"))?)?,
        sha256: setup["sha256"]
            .as_str()
            .and_then(parse_sha256)
            .ok_or_else(|| format!("release {tag} has no checksum"))?,
    })
}

/// A digest written as 64 hex digits.
fn parse_sha256(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut digest = [0u8; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(digest)
}

/// What the Settings window shows about updates.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum Status {
    /// Not checked yet since startup.
    Idle,
    Checking,
    UpToDate {
        /// Unix time of the check, in seconds.
        checked_at: u64,
    },
    Available {
        version: String,
    },
    Installing {
        version: String,
    },
    Failed {
        message: String,
    },
}

struct State {
    status: Status,
    /// The newer release found by the last check, if any.
    release: Option<Release>,
    /// The version the notification was last shown for, so each new version
    /// is announced once.
    notified: Option<Version>,
}

static STATE: Mutex<State> = Mutex::new(State {
    status: Status::Idle,
    release: None,
    notified: None,
});

#[derive(Clone, Serialize)]
pub(crate) struct UpdatePayload {
    current: &'static str,
    auto_check: bool,
    /// The newer version found, even after a failed install: it can be
    /// tried again.
    available: Option<String>,
    #[serde(flatten)]
    status: Status,
}

pub(crate) fn payload() -> UpdatePayload {
    let (status, available) = STATE
        .lock()
        .map(|state| {
            (
                state.status.clone(),
                state.release.as_ref().map(|release| release.name.clone()),
            )
        })
        .unwrap_or((Status::Idle, None));
    UpdatePayload {
        current: env!("CARGO_PKG_VERSION"),
        auto_check: AUTO_CHECK.load(Ordering::SeqCst),
        available,
        status,
    }
}

/// The version an "Update to …" item should offer, if any.
pub(crate) fn available_version() -> Option<String> {
    let state = STATE.lock().ok()?;
    match &state.status {
        Status::Installing { .. } | Status::Checking => None,
        _ => state.release.as_ref().map(|release| release.name.clone()),
    }
}

fn set_status(app: &AppHandle, status: Status) {
    if let Ok(mut state) = STATE.lock() {
        state.status = status;
    }
    let _ = app.emit(STATUS_EVENT, payload());
    refresh_tray_menu(app);
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Starts the automatic checks, and deletes the installer of a previous update.
pub(crate) fn start(app: &AppHandle) {
    let app = app.clone();
    let spawned = thread::Builder::new()
        .name("switcher-updates".into())
        .spawn(move || {
            thread::sleep(FIRST_CHECK_DELAY);
            // Not sooner: the installer that started this version may still
            // have been running.
            remove_downloaded_installer();
            loop {
                if AUTO_CHECK.load(Ordering::SeqCst) {
                    check(&app, false);
                }
                thread::sleep(CHECK_INTERVAL);
            }
        });
    if let Err(error) = spawned {
        log::warn!("unable to start the update checks: {error}");
    }
}

/// Asks the update server for the latest release. A newer one is announced with a
/// notification the first time it is seen, unless `manual` (the user is
/// looking at the result already). Blocking: call it off the main thread.
pub(crate) fn check(app: &AppHandle, manual: bool) {
    let busy = STATE
        .lock()
        .is_ok_and(|state| matches!(state.status, Status::Checking | Status::Installing { .. }));
    if busy {
        return;
    }
    let previous = STATE.lock().map(|state| state.status.clone()).ok();
    set_status(app, Status::Checking);
    let latest = fetch(&format!("{SERVER_PREFIX}latest"))
        .and_then(|body| serde_json::from_slice(&body).map_err(|error| error.to_string()))
        .and_then(|json: serde_json::Value| parse_release(&json));
    match latest {
        Ok(release) if release.version > current_version() => {
            log::info!("update available: {}", release.name);
            let announce = {
                let mut state = match STATE.lock() {
                    Ok(state) => state,
                    Err(_) => return,
                };
                let announce = !manual && state.notified != Some(release.version);
                state.notified = Some(release.version);
                state.release = Some(release.clone());
                announce
            };
            set_status(
                app,
                Status::Available {
                    version: release.name.clone(),
                },
            );
            if announce {
                if let Err(error) = toast::show_update_toast(app, &release.name) {
                    log::warn!("unable to show the update notification: {error}");
                }
            }
        }
        Ok(release) => {
            log::info!("up to date (latest release {})", release.name);
            if let Ok(mut state) = STATE.lock() {
                state.release = None;
            }
            set_status(
                app,
                Status::UpToDate {
                    checked_at: unix_now(),
                },
            );
        }
        Err(error) => {
            log::warn!("unable to check for updates: {error}");
            // A failed background check keeps an update already found.
            match previous {
                Some(status @ Status::Available { .. }) if !manual => set_status(app, status),
                _ => set_status(
                    app,
                    Status::Failed {
                        message: format!("Could not check for updates: {error}"),
                    },
                ),
            }
        }
    }
}

/// Installs the available update from a worker thread, then restarts. On
/// failure the Settings window shows why; started from the tray or a
/// notification, a message box does.
pub(crate) fn install_in_background(app: &AppHandle, from_settings: bool) {
    let app = app.clone();
    let spawned = thread::Builder::new()
        .name("switcher-update-install".into())
        .spawn(move || {
            if let Err(error) = install(&app, from_settings) {
                log::error!("update failed: {error}");
                set_status(
                    &app,
                    Status::Failed {
                        message: format!("The update failed: {error}"),
                    },
                );
                if !from_settings {
                    show_error_message(&format!("Window Switcher could not update: {error}"));
                }
            }
        });
    if let Err(error) = spawned {
        log::error!("unable to start the update: {error}");
    }
}

fn install(app: &AppHandle, reopen_settings: bool) -> Result<(), String> {
    let release = {
        let state = STATE
            .lock()
            .map_err(|_| "the update state is unavailable")?;
        if matches!(state.status, Status::Installing { .. }) {
            return Ok(());
        }
        state.release.clone().ok_or("no update is available")?
    };
    set_status(
        app,
        Status::Installing {
            version: release.name.clone(),
        },
    );
    log::info!("downloading {}", release.setup_url);
    let setup = fetch(&release.setup_url)?;
    if http::sha256(&setup)? != release.sha256 {
        return Err("the download does not match the release's checksum".into());
    }
    signature::verify(&setup, &fetch(&release.signature_url)?, &release.name)?;
    let path = installer_path();
    fs::write(&path, &setup)
        .map_err(|error| format!("unable to save {}: {error}", path.display()))?;
    // Held until this process exits, so what was checked is what runs.
    let _verified = open_verified(&path, release.sha256)?;

    run_elevated(
        &path,
        &installer_parameters(is_installed(), reopen_settings),
        None,
    )
    .map_err(|error| match error {
        RelaunchError::Cancelled => {
            "Windows did not grant the administrator rights the installer needs".to_string()
        }
        RelaunchError::Failed(reason) => format!("unable to start the installer: {reason}"),
    })?;
    log::info!("installing {}; this instance exits", release.name);
    app.exit(0);
    Ok(())
}

/// Opens the downloaded installer so that nothing can change or replace it
/// while the handle is open, then checks its digest. It is about to run with
/// administrator rights from a folder any of the user's programs can write.
fn open_verified(path: &Path, expected: [u8; 32]) -> Result<File, String> {
    let read = || -> std::io::Result<(File, Vec<u8>)> {
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(path)?;
        let mut contents = Vec::new();
        file.read_to_end(&mut contents)?;
        Ok((file, contents))
    };
    let (file, contents) =
        read().map_err(|error| format!("unable to read {}: {error}", path.display()))?;
    if http::sha256(&contents)? != expected {
        return Err("the downloaded installer was changed".into());
    }
    Ok(file)
}

/// The options of Tauri's NSIS installer: `/P` shows progress only, `/R`
/// starts the app when done, with what follows `/ARGS`. `/UPDATE` leaves the
/// shortcuts alone, so it is only for a copy that was installed.
fn installer_parameters(installed: bool, reopen_settings: bool) -> String {
    let mut parameters = String::from("/P /R");
    if installed {
        parameters.push_str(" /UPDATE");
    }
    if reopen_settings {
        parameters.push_str(" /ARGS ");
        parameters.push_str(OPEN_SETTINGS_FLAG);
    }
    parameters
}

fn installer_path() -> PathBuf {
    env::temp_dir().join("Window-Switcher-update-setup.exe")
}

fn remove_downloaded_installer() {
    let path = installer_path();
    if path.exists() {
        match fs::remove_file(&path) {
            Ok(()) => log::info!("removed {}", path.display()),
            Err(error) => log::warn!("unable to remove {}: {error}", path.display()),
        }
    }
}

/// Opens the available release's page (or the latest one's) in the browser.
pub(crate) fn open_release_page() {
    let page = STATE
        .lock()
        .ok()
        .and_then(|state| state.release.as_ref().map(|release| release.page.clone()))
        .unwrap_or_else(|| format!("{RELEASES_PAGE_PREFIX}latest"));
    let page: Vec<u16> = page.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the strings outlive the call.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(page.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions_parse_and_compare() {
        assert_eq!(parse_version("v0.3.1"), Some((0, 3, 1)));
        assert_eq!(parse_version("1.10.0"), Some((1, 10, 0)));
        assert!(parse_version("v0.10.0") > parse_version("v0.9.9"));
        assert_eq!(parse_version("v0.4.0-beta"), None);
        assert_eq!(parse_version("v0.4"), None);
        assert_eq!(parse_version("v0.4.0.1"), None);
        assert_eq!(parse_version("latest"), None);
        assert_ne!(current_version(), (0, 0, 0));
    }

    const HEX: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn release_json(tag: &str, name: &str, url: &str, sha256: Option<&str>) -> serde_json::Value {
        json!({
            "app": "window-switcher",
            "tag": tag,
            "files": [
                { "name": name, "size": 3, "sha256": sha256, "url": url },
                { "name": format!("{name}.sig"), "size": 3, "url": format!("{url}.sig") },
            ],
        })
    }

    #[test]
    fn a_release_needs_its_installer_and_checksum() {
        let name = "Window-Switcher-v0.7.0-x64-setup.exe";
        let url = format!("{SERVER_PREFIX}releases/v0.7.0/files/{name}");
        let release = parse_release(&release_json("v0.7.0", name, &url, Some(HEX))).unwrap();
        assert_eq!(release.version, (0, 7, 0));
        assert_eq!(release.name, "0.7.0");
        assert_eq!(release.setup_url, url);
        assert_eq!(release.signature_url, format!("{url}.sig"));
        assert_eq!(release.sha256, http::sha256(b"abc").unwrap());
        assert!(release.page.ends_with("/tag/v0.7.0"));

        assert!(parse_release(&release_json("v0.7.0", name, &url, None)).is_err());
        assert!(parse_release(&release_json("v0.7.0", "other.exe", &url, Some(HEX))).is_err());
        assert!(parse_release(&release_json("nightly", name, &url, Some(HEX))).is_err());
        let mut unsigned = release_json("v0.7.0", name, &url, Some(HEX));
        unsigned["files"].as_array_mut().unwrap().pop();
        assert!(parse_release(&unsigned).is_err());
    }

    #[test]
    fn the_key_is_only_sent_to_the_update_server() {
        let name = "Window-Switcher-v0.7.0-x64-setup.exe";
        for url in [
            "https://example.com/setup.exe",
            "https://updates.navu.uk.example.com/v1/apps/window-switcher/x",
            "http://updates.navu.uk/v1/apps/window-switcher/x",
        ] {
            assert!(parse_release(&release_json("v0.7.0", name, url, Some(HEX))).is_err());
        }
    }

    #[test]
    fn checksums_parse() {
        assert_eq!(parse_sha256(HEX), Some(http::sha256(b"abc").unwrap()));
        assert_eq!(parse_sha256("abc"), None);
        assert_eq!(parse_sha256(""), None);
        assert_eq!(parse_sha256(&format!("{}zz", &HEX[..62])), None);
    }

    /// `cargo test -- --ignored the_update_server` with the key set.
    #[test]
    #[ignore = "needs the network and the update key"]
    fn the_update_server_hands_out_files() {
        let latest = fetch(&format!("{SERVER_PREFIX}latest")).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&latest).unwrap();
        for file in json["files"].as_array().unwrap() {
            let body = fetch(file["url"].as_str().unwrap()).unwrap();
            let expected = parse_sha256(file["sha256"].as_str().unwrap()).unwrap();
            assert_eq!(http::sha256(&body).unwrap(), expected);
        }
        assert!(http::get(&format!("{SERVER_PREFIX}latest"), "rg_wrong").is_err());
    }

    #[test]
    fn only_an_installed_copy_is_updated_in_place() {
        assert_eq!(installer_parameters(true, false), "/P /R /UPDATE");
        assert_eq!(
            installer_parameters(true, true),
            "/P /R /UPDATE /ARGS --open-settings"
        );
        assert_eq!(installer_parameters(false, false), "/P /R");
    }

    #[test]
    fn a_verified_installer_cannot_be_changed_while_held() {
        let path = env::temp_dir().join(format!("window-switcher-test-{}", std::process::id()));
        fs::write(&path, b"abc").unwrap();
        assert!(open_verified(&path, [0; 32]).is_err());
        let held = open_verified(&path, http::sha256(b"abc").unwrap()).unwrap();
        assert!(fs::write(&path, b"other").is_err());
        assert!(fs::remove_file(&path).is_err());
        drop(held);
        fs::remove_file(&path).unwrap();
    }
}
