# Float

A floating dynamic notch for Windows desktops, written in native Rust.

![The open notch over a game](design/game-overlay.jpg)

`BRIEF.md` has the goals, rules and build order. `design/prototype.html` is the
source of truth for how Float looks and moves.

## Status

Build steps 1 and 2 of 4: the window, motion and game shortcut, with live music, volume,
mic, PC load and clock. The timer and file drop are still placeholders, and there is no
settings window yet.

Music comes from the Windows media controls, so it works with any app that reports to
them, such as Spotify or a browser tab.

## Build

You need Windows 10 or 11, [Rust](https://rustup.rs), and the Visual Studio Build
Tools with the C++ tools and a Windows SDK.

```powershell
cargo run --release
```

Hover over the notch or press `Alt` + `` ` `` to open it, and `Esc` to close it. The tray icon
has the placeholder controls and Quit.

If linking fails with a path error, the folder path is too long. Move the project
somewhere shorter or set `CARGO_TARGET_DIR`.

## Test

```powershell
cargo test
cargo build --release
cargo run --release --example probe -- check
cargo run --release --example probe -- live
cargo run --release --example probe -- measure
```

`probe` runs the real app on your PC. `check` moves the pointer and covers the screen
for a few seconds. `live` plays a silent stand-in song, nudges the volume and mutes the
mic, then puts them back. `measure` reports RAM and CPU.

## Measurements

Step 2 build, 22 December 2026. Ryzen 5 7600, Radeon RX 9070 XT, Windows 11. Each row is
one 9 second sample. RAM is the private working set, the figure Task Manager shows.

| State | RAM | CPU, share of one core |
|---|---|---|
| Hidden, after being open | 13.5 MB | 0.000% |
| Playing, dimmed | 8.7 MB | 0.000% |
| Playing, timer counting | 9.3 MB | 0.17% |
| Open, playing | 13.8 MB | 0.17% |

Float draws with the Windows software driver (WARP) because the graphics card driver
added 15 to 19 MB in step 1. Set `FLOAT_GPU=1` to compare. Work done by the Windows
compositor (`dwm.exe`) is not counted here.

## Workflow

`main` always builds. Work happens on a branch and lands through a pull request once
CI passes. Pushing a tag such as `v0.1.0` drafts a release with the exe attached.

## Licences

Hanken Grotesk is bundled under the SIL Open Font License, in `assets/fonts/OFL.txt`.
