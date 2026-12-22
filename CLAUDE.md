# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

A Windows window and app switcher (Alt+backtick, Win+Tab) built with Rust and Tauri, with a plain TypeScript interface. `README.md`
covers behaviour, settings, installation and the build tools you need.

## Commands

```powershell
npm ci
npx tsc --noEmit                      # type check
npm test                              # interface tests (Vitest)
npx vitest run src/grid.test.ts       # one test file
npm run build                         # type check and build the pages into dist/
npm run tauri dev                     # run the app
npm run release                       # build the installer
```

In `src-tauri/`, from a Visual Studio developer shell (see README):

```powershell
cargo clippy --all-targets -- -D warnings
cargo test
cargo test switcher::session          # tests of one module
```

- Clippy is the only linter. CI runs the type check, both test suites and Clippy.
- Running the app installs a global keyboard hook, and `npm run install:local` replaces the installed copy. Do either only when the user asks.

## Releases

A push to `master` only runs CI. A `v*` tag builds, signs and publishes the installer, which installed copies then offer as an update. Tag only when the
user asks. The version must first be raised in `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `Cargo.lock` and `tauri.conf.json`; the workflow only
compares the tag with `tauri.conf.json`.

## Architecture

**Key press to switch.** `input/hook.rs` sees every key press in Windows, and Windows removes a hook that is too slow. So it only calls the pure `decide_key` (`input/decide.rs`)
and posts a `Command`. All slow work (listing windows, showing the overlay, activating) runs in order on the thread in `switcher/controller.rs`. Never add blocking work
to the hook. Each opening has a `generation` number, and late messages for an older one are ignored.

**Which windows, which card.** `targets/enumerate.rs` picks the windows, `identity.rs` decides which app a window belongs to (with a special case for Chrome profiles),
and `grouping.rs` makes the cards.

**Overlay.** `ipc.rs` defines what the pages receive and call; `src/payload.ts` checks it again on the page side, so change both. Live previews are drawn by
Windows above the page (`thumbnails.rs`), so HTML cannot cover them; icons on top of them come from `icon_layer.rs`.

**Must change together:**
- A new command: the function in `ipc.rs`, `generate_handler!` in `main.rs`, `COMMANDS` in `build.rs`, and the page's file in `capabilities/`. A Rust test checks the last two.
- Card sizes: the constants in `overlay.rs`, `src/style.css` and `src/preview-fit.ts`.
- A new setting: `AppConfig` in `config.rs`, its live value (most are in `settings_model.rs`) loaded in `setup_app` in `main.rs`, `SettingsPayload` and `set_setting` in `ipc.rs`, and
  `settings.html` with `src/settings.ts`. Settings are saved first and made live after, under the config lock.

**Start with Windows** is not in `config.json`: `startup.rs` reads and writes either a registry entry or, with Run as administrator, a scheduled task. Never both.

**Updates** (`update/`) come from the update server, not directly from GitHub, although some comments still say GitHub. They need
`WINDOW_SWITCHER_UPDATE_KEY` at build time. The installer's name in the release workflow and in `parse_release` must match, and the
public key in `signature.rs` must match the signing secret, or installed copies refuse every update.
