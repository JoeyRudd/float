# Float

A floating dynamic notch for Windows desktops, written in native Rust.

![The open notch over a game](design/game-overlay.jpg)

`BRIEF.md` has the goals, rules and build order. `design/prototype.html` is the
source of truth for how Float looks and moves, `design/fps.html` for the FPS
counter, and `design/launcher.html` for the installer, the window and the tray.

## Status

Build steps 1 to 3 of 4: the window, motion and game shortcut, live music, volume, mic, PC
load and clock, the timer, file drop, the settings window and the FPS counter. From step 4,
the installer and app icon are done.

Music comes from the Windows media controls, so it works with any app that reports to
them, such as Spotify or a browser tab.

## Install

Run `float-setup.exe`. It installs for your account only, so it doesn't ask for an
administrator. Run a newer one to update. Windows may warn about an unknown publisher,
because Float isn't signed. Uninstall it from Windows Settings, Apps. Your settings file stays.

Opening Float shows its window, also when it is already running. Closing or minimising the
window leaves Float in the tray and gives the window's memory back. Click the tray icon to
open the window, or right click it for the menu.

## Build

You need Windows 10 or 11, [Rust](https://rustup.rs), and the Visual Studio Build
Tools with the C++ tools and a Windows SDK.

```powershell
cargo run --release
```

Hover over the notch or press `Alt` + `` ` `` to open it, and `Esc` to close it. The tray
menu has the timer and Quit. Add `-- --tray` to start without the window, as Windows does.

- **Timer:** start one from the tray, or put Timer in a bubble (Settings, Contents). Tap
  the bubble to start or pause, and scroll over it to change the time.
- **Files:** drag files onto the notch, or onto the top edge of the screen when it is
  hidden. Drag the file icon out again when you need them. Float only remembers where the
  files are, until it quits. It never copies or moves them.
- **FPS:** turn on the counter in Settings, Games, or put FPS in a bubble. Float counts the
  frames Windows announces (ETW), as PresentMon does, and never touches the game. Windows
  only allows that for the Performance Log Users group, so the first time it asks an
  administrator to add you, and you sign out and back in once.
  **Known problem:** anything Float shows over a game, the counter or the open notch, can
  upset variable refresh rate (VRR). On the PC below it does at 1440p 320 Hz. In tests with
  a stand-in counter it did not at 240 Hz or lower. `layer/` tries a way around this for
  Vulkan games. It is an experiment, and nothing installs it yet.

Settings are kept in `%APPDATA%\Float\settings.txt`.

To build the installer, get [Inno Setup 6](https://jrsoftware.org/isinfo.php), then run its
`ISCC.exe` on `installer/float.iss` after a release build. It writes `target/float-setup.exe`.

If linking fails with a path error, the folder path is too long. Move the project
somewhere shorter or set `CARGO_TARGET_DIR`.

## Test

```powershell
cargo test
cargo build --release
cargo run --release --example probe -- check
cargo run --release --example probe -- live
cargo run --release --example probe -- settings
cargo run --release --example probe -- files
cargo run --release --example probe -- fps
cargo run --release --example probe -- measure
```

`probe` runs the real app on your PC. `check` moves the pointer and covers the screen
for a few seconds, then opens Float as an app and sends it to the tray. `live` plays a silent stand-in song, nudges the volume and mutes the
mic, then puts them back. `settings` clicks through the settings window and presses keys.
`files` drags a file in and out with the real pointer and runs a one minute timer.
`fps` compares the counter with fullscreen DirectX and OpenGL windows that know their own
rate. `measure` reports RAM and CPU. Your own settings are left alone.

## Measurements

Launcher build, 22 December 2026. Ryzen 5 7600, Radeon RX 9070 XT, Windows 11. Each row is
one 9 second sample. RAM is the private working set, the figure Task Manager shows.
Windows counts CPU time in steps of about 0.17% here, so small figures are rough.

| State | RAM | CPU, share of one core |
|---|---|---|
| Playing, dimmed | 9.4 MB | 0.000% |
| Playing, timer counting | 9.7 MB | 0.000% |
| Open, playing | 14.1 MB | 0.17% |
| Hidden, after being open | 14.2 MB | 0.000% |
| Window open | 22.8 MB | 0.000% |
| Hidden, after sending the window to the tray | 15.2 MB | 0.000% |
| Counting frames in a 144 FPS game (step 3 build) | 10.4 MB | 0.17% |

Float draws with the Windows software driver (WARP) because the graphics card driver
added 15 to 19 MB in step 1. Set `FLOAT_GPU=1` to compare. Work done by the Windows
compositor (`dwm.exe`) is not counted here.

## Workflow

`main` always builds. Work happens on a branch and lands through a pull request once
CI passes. Pushing a tag such as `v0.1.0` drafts a release with the installer and exe attached.

## Licences

Hanken Grotesk is bundled under the SIL Open Font License, in `assets/fonts/OFL.txt`.
