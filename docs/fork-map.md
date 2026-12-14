# Fork map

Custom pieces in this fork of Wu (`khoavd001/wu-but-more-tool`). Upstream is `dstrml/wu`. History was rewritten, so new upstream commits are cherry-picked onto `main` rather than merged by SHA.

## Release

- `Makefile` target `release` runs `script/release-mac.sh`.
- The script builds the macOS `wu` binary, wraps `/Applications/Wu.app`, writes `Wu-aarch64.dmg`, pushes `main`, and uploads the GitHub release for the version in `crates/wu/Cargo.toml`.
- If the current branch is not `main`, the script merges it into `main` first.
- `script/install.sh` installs that DMG and refreshes the Flutter debug bar under `~/.config/wu/extensions/flutter-console`.

## Update notice

- `crates/auto_update/src/auto_update.rs` reads releases from `khoavd001/wu-but-more-tool`.
- Any tag newer than the running version shows the title-bar update banner. The check is semver, not a fixed `1.8` line.
- `crates/release_channel/src/lib.rs` polls on both the `dev` and `stable` channels. This fork ships `crates/wu/RELEASE_CHANNEL` as `dev`.

## Flutter run and devices

- `crates/title_bar/src/flutter_run.rs` is the title-bar play button and config menu. It reads `.wu/debug.json`, `.zed/debug.json`, or `.vscode/launch.json`.
- `crates/wu/src/wu/flutter_device.rs` is the status-bar device. It uses `flutter` on `PATH` when that file exists, otherwise `<project>/.fvm/flutter_sdk/bin/flutter`. The label is a device returned by the last scan, or `No Device`.

## Debug panel

- `crates/debugger_ui/src/debugger_panel.rs` has the Move menu and the button that asks the debug bar to appear.
- `crates/debugger_ui/src/session/running.rs` puts Frames, Breakpoints, Console, Variables, and Terminal in one tab pane when the dock axis is vertical (bottom or top).
- `crates/debugger_ui/src/session/running/console.rs` filters console text. New git files are opened as files from `crates/git_ui/src/git_panel.rs`, not as diffs.

## Debug bar and DevTools

- `extensions/flutter-console/bin/color_dap.py` proxies the Flutter debug adapter, starts the bar when a session starts, and does not open DevTools until the bar button is pressed.
- `extensions/flutter-console/gui/DebugBar.swift` is that bar. It sits on the front Wu window, including a display above the primary screen.
- `crates/gpui_macos/src/webview.rs` is the in-window DevTools pane: header, close button, and a left-edge resize.

## Git panel and docks

- `crates/git_ui/src/git_panel.rs` lists each change as its full repo path, including the file extension. Discard All applies to the unstaged section.
- `crates/workspace/src/dock.rs` and `crates/workspace/src/workspace.rs` add a top dock beside left, bottom, and right.
- `crates/editor/src/element/header.rs` shows that same full path on a diff header.
