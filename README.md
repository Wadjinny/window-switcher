# Window Switcher

A Windows 11-style switcher built with Rust and Tauri. It replaces the two AutoHotkey scripts with one native process and its own overlay - no temporary taskbar edits, no Alt+Tab list manipulation, and no window-style changes.

## Shortcuts

- `` Alt+` `` (and the matching French `Alt+²` key): cycle windows belonging to the current application.
- `Shift` reverses the direction.
- `Win+Tab`: cycle application groups, one card per application identity.
- While the switcher is open, `←` / `→` move to the previous / next item (wrapping around), and `↑` / `↓` move between rows of the grid. In the vertical layout it is the other way round: `↑` / `↓` step through the list, and `←` / `→` move between its columns.
- Release `Alt` / `Win` to activate the selected item; press `Esc` to cancel. Clicking an item activates it right away; hovering only highlights it.

Shortcuts are matched by **physical key position** (virtual key plus scan code), so `` Alt+` `` works on both QWERTY (backtick) and AZERTY (`²`) layouts.

## Grouping: one card per app identity

Cards are grouped by **AppUserModelID (AUMID)** whenever a window exposes one, and by executable path otherwise:

- Packaged/UWP apps and Start-menu apps are grouped by their AUMID.
- Browser PWAs (for example a Chrome "install app" shortcut) have their own AUMID, so each PWA appears as its own card instead of being merged into Chrome.
- Regular Chrome windows from the same installation share one Win+Tab card across profiles. Alt+Backtick lists all their windows, including snapped windows.
- Classic Win32 programs without an AUMID group by full executable path (so two copies of the same app installed in different folders are separate cards).

This mirrors how the Windows taskbar groups windows and is why elevated, packaged, and PWA windows can be switched without touching their window styles.

## Tray icon and quitting

Click the tray icon for **Quit Window Switcher**. The overlay itself has no decorations and no taskbar entry, and it is configured as not closable (`closable: false`), so the tray menu is the supported way to exit.

## Single instance

Only one copy runs. Launching `Window Switcher.exe` again while it is already running exits immediately instead of installing a second tray icon and a duplicate keyboard hook.

## Non-activating overlay

The overlay is intentionally non-activating (`focusable: false`). The original target window stays focused until selection, which makes modifier-release switching reliable. The window is also transparent, always on top, hidden from the taskbar, and uses `noRedirectionBitmap` to avoid a white flash before the webview paints. Its `center: true` / fixed width only affect the very first frame; the Rust side repositions and resizes it per monitor on every show.

## Why this avoids the AHK failure mode

The AutoHotkey window switcher temporarily removed unrelated entries from Windows' own Alt+Tab/taskbar model. That cannot handle elevated and packaged windows consistently. This project instead:

1. Enumerates eligible top-level windows using the Win32 API.
2. Uses one eligibility policy for both switchers.
3. Displays its own Tauri overlay.
4. Activates the selected `HWND` directly.

It never hides another app, edits its taskbar registration, or changes its window styles.

## Run (development)

```powershell
git clone https://github.com/Wadjinny/window-switcher.git
cd window-switcher
npm install
npm run tauri dev
```

Run this from a **Developer PowerShell for VS 2022** (or after calling
`vcvars64.bat`). A `link.exe` from another toolchain on your `PATH` (for
example coreutils) otherwise shadows the MSVC linker and the build fails.

Building a Tauri Windows application requires the **Desktop development with C++** workload and a Windows SDK from Visual Studio Build Tools. The Windows SDK must include its `Lib` directory (for example, `kernel32.lib`).

Run the app elevated if you also need to enumerate and activate elevated windows such as Task Manager.

## Install

Download `Window-Switcher-<version>-x64-setup.exe` from the latest [GitHub release](../../releases) and run it; the `.sha256` file next to it lets you verify the download.

It installs for every user of the PC, so Windows asks for administrator rights. Window Switcher goes to `C:\Program Files\Window Switcher` (you can pick another folder), with a Start menu entry and an optional desktop shortcut. A running copy is closed first. Settings are kept per user (see [Configuration](#configuration)).

- **Update**: from the notification, the tray menu or Settings. The app asks `updates.navu.uk` (the `release-gate` project) for the latest release, downloads the new installer through it, checks its SHA-256 and the project's signature, and runs it; Windows asks for administrator rights, then the new version starts by itself.
- **Uninstall**: from Windows' **Settings > Apps > Installed apps**. This also removes the **Start with Windows** entry of the user who uninstalls; `%APPDATA%\Window Switcher` is left in place.
- **Unattended**: `/S` installs silently and `/P` shows only a progress bar; add `/R` to start the app afterwards.

Notes:

- The installer has no Windows code-signing certificate, so Windows SmartScreen may warn ("Windows protected your PC" → *More info* → *Run anyway*).
- The app needs the **WebView2 runtime**, present by default on Windows 11. The installer downloads it if it is missing.

### Coming from the portable exe (0.5.0 and earlier)

Those versions cannot update themselves to an installed one: run the installer once. It closes the portable copy, your settings carry over, and **Start with Windows** moves to the installed copy the first time that runs. You can then delete the old exe.

## Release build

```powershell
npm run release         # or: npm run tauri build
npm run install:local   # runs the installer just built
```

Checking for updates needs the app's release-gate key at build time, in `WINDOW_SWITCHER_UPDATE_KEY`: an environment variable, or a line in a git-ignored `.env`. The release workflow takes it from the repository secret of that name. Without it the app works but cannot update itself. The key ends up inside the program, so it must only be able to read this app's releases. If you revoke it, installed copies need the next version installed by hand.

The release workflow signs the installer with the `UPDATE_SIGNING_KEY` and `UPDATE_SIGNING_PASSWORD` repository secrets, and the app only installs updates signed with that key (`src-tauri/src/update/signature.rs`). If the key is lost, installed copies refuse every later update and need a new version installed by hand.

The installer is written to `src-tauri\target\release\bundle\nsis\`. For just the executable, run `npm run tauri build -- --no-bundle`.

## CI and releases

- **CI** (`.github/workflows/ci.yml`) runs on every push and pull request: type check, Vitest, `cargo clippy` and `cargo test` on Windows.
- **Release** (`.github/workflows/release.yml`) runs when a `v*` tag is pushed, or manually from the Actions tab. It runs the tests, builds the installer and publishes a GitHub release with it, its signature and its SHA-256.

To cut a release, raise the version in `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` and `src-tauri/tauri.conf.json`, commit, push `master`, and once CI passes push the matching tag:

```powershell
git tag v<version>
git push origin v<version>
```

The workflow refuses a tag that does not match `tauri.conf.json`. Installed copies then offer the new version at their next check.

## Configuration

On first launch it creates:

`%APPDATA%\Window Switcher\config.json`

```json
{
  "window_hotkey": "Alt+Backtick",
  "app_hotkey": "Win+Tab"
}
```

Both values accept a modifier and a key joined by `+`. Matching is case-insensitive and spaces are ignored.

| Part | Accepted values |
| --- | --- |
| Modifier | `Alt`, `Win` (also `Windows`) |
| Key | `Tab`, `Backtick`, `` ` ``, `Oem3`, `²`, `Oem8` |

`Backtick`, `` ` ``, `Oem3`, `²`, and `Oem8` are aliases for the same physical key (scan code `0x29`), so the setting keeps working when the keyboard layout changes. Anything unrecognised falls back to the defaults shown above.

The easiest way to change them is the tray menu's **Settings…** window: click a shortcut, then hold Alt or Win and press Tab or the backtick key (Esc cancels). It rejects combinations the hook cannot use (Ctrl, Shift, other keys, the same shortcut twice), applies the new hotkeys immediately and writes them here. **Reset to defaults** restores the values above.

If you edit the file by hand instead, restart the application - the file is read once at startup.

### The Settings window in the switcher

By default the switcher leaves the Settings window out: the shortcuts still work while it is in front, but they act on the app you came from, and Settings never gets a card, so you cannot switch back to it. Tick **Include this Settings window in the switcher** (stored as `"settings_in_switcher": true`) to treat it like any other window: it gets its own card, and switching from it starts at the previous app. While a shortcut field is recording, key presses in Settings still go to the recorder instead of opening the switcher, whatever this option says.

## Start with Windows

The Settings window's **Start with Windows** checkbox adds a per-user entry named `Window Switcher` under

`HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`

pointing at the quoted path of the exe that is running, so it starts when you sign in. No admin rights are needed. Unticking it removes the entry. The setting is not stored in `config.json`: the checkbox always shows what Windows will do, and it shows as off if you disable the entry in Task Manager's **Startup apps** page (ticking it again re-enables it).

With **Run as administrator** also on, a `Run` entry is not enough: Windows starts those without administrator rights. Window Switcher then uses a scheduled task instead, also named `Window Switcher` (in the root of Task Scheduler), that starts the exe at your sign-in with **Run with highest privileges**, so it starts elevated without a UAC prompt. It removes the `Run` value when it creates the task, and the other way round when you turn **Run as administrator** off; only one of the two exists at a time. Creating or removing that task needs administrator rights, so the switch happens in the elevated copy: until then the `Run` value stays, and at sign-in it starts the app normally, which then asks for elevation and swaps the `Run` value for the task. Disabling the task in Task Scheduler shows **Start with Windows** as off.

Because the entry points at the running exe, turn it on from the installed copy, not from a build under `target\`. The installed copy also takes over an entry left by a portable one.

## Run as administrator

Windows does not let a program without administrator rights look into, activate or send keys to the windows of programs that run as administrator (Task Manager, an elevated terminal, installers...), and the switcher's keyboard hook gets no keys while one of them is in front. Tick **Run as administrator** in Settings (stored in `config.json` as `"run_as_admin": true`) to run Window Switcher elevated so those windows work like any other.

- Ticking it while running normally restarts Window Switcher through the UAC prompt; the new copy reopens Settings. If you decline the prompt, it keeps running as before and the box turns back off.
- With it on, every launch without administrator rights asks for them once (UAC prompt). Declining keeps that session running without them; the setting stays on for next time. A launch at sign-in through **Start with Windows** needs no prompt (see above).
- Unticking it takes effect at the next start; until then the app stays elevated. Settings shows whether the running copy is elevated.

This is meant for accounts that are administrators. On a standard account, the UAC prompt asks for an administrator's password and the elevated copy would run as that other account, with its own settings.

## License

[MIT](LICENSE)
