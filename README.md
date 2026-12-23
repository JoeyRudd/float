![Float: music, volume, timers and files in a notch on your Windows desktop](design/hero.png)

# Float

[![CI](https://github.com/JoeyRudd/float/actions/workflows/ci.yml/badge.svg)](https://github.com/JoeyRudd/float/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/JoeyRudd/float?color=b4461f)](https://github.com/JoeyRudd/float/releases/latest)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-131312)](LICENSE)

A little floating notch for your Windows desktop, a bit like the iPhone's Dynamic Island. It's
native Rust, with no Electron or web view, and uses 9 to 15 MB of RAM on my PC.

**[Download for Windows 10 and 11](https://github.com/JoeyRudd/float/releases/latest)**

![The notch opening, skipping a song, changing the volume, muting the mic and holding a file](design/demo.gif)

<sub>Recorded from the [design prototype](design/prototype.html) that the app is built to match.</sub>

## What it does

- **Music:** what's playing, with previous, play/pause, next and seek. It works with any app that
  reports to the Windows media controls, such as Spotify or a browser tab.
- **Sound:** shows the volume when it changes, switches between headphones and speakers, and mutes
  the mic.
- **Files:** drop files on it, then drag them out somewhere else.
- **Timer, clock and PC load:** CPU, GPU and RAM use.
- **Games:** opens over borderless games with a shortcut.
- **Monitors:** stays on your main monitor, or follows the one you're using.

The app itself, open and closed:

![Screenshot of Float open, with music, the clock and PC load](design/screenshot-open.png)

![Screenshot of Float closed, with a song playing and a timer](design/screenshot-playing.png)

### Make it yours

Pick a theme, an accent colour and a size. Choose what the two small bubbles show, or turn them off,
which PC readings you see, and whether volume and mic changes pop up.

| Look | Contents |
| --- | --- |
| ![Look settings: theme, accent and size](design/settings-look.png) | ![Contents settings: what the bubbles show](design/settings-contents.png) |

<sub>Settings pictures are from the design prototype.</sub>

## Use it

Get `float-setup.exe` from the [latest release](https://github.com/JoeyRudd/float/releases/latest).
It installs for your account only. Float isn't signed, so Windows may warn about an unknown publisher.

| To | Do this |
| --- | --- |
| Open it | Hover over it, or press `Alt` + `` ` `` |
| Close it | Move away, or press `Esc` |
| Change the volume | Scroll over it |
| Start a timer, open settings or quit | Right click the tray icon |

Closing the settings window leaves Float in the tray.

Float only remembers where dropped files are, until it quits. It never copies or moves them.

## How it works

It uses the Windows APIs directly: Direct2D and DirectWrite draw it, and DirectComposition animates
it. Two parts worth a look:

- Windows' own compositor plays the animations, so Float does no work per frame.
- One window draws the notch and a second, invisible one takes the mouse. The second is cut to
  the exact shapes on screen, so clicks in the gaps reach the app behind.

On my PC (Ryzen 5 7600, RX 9070 XT) it used 9 to 15 MB of RAM, or 23 MB with the window open,
and close to 0% CPU. Those are single 9 second samples from 22 December 2026, and don't count
work done by the Windows compositor.

## Known problems

- While it's open over a game it can upset variable refresh rate (VRR). It does on my PC at
  1440p 320 Hz.
- Use borderless in games. In exclusive fullscreen, opening the notch can knock the game out of
  fullscreen. It did with my DirectX 11 test game.
- While it's open over a borderless game, frames reach the screen about 3 ms later (9.2 ms
  instead of 6.1 ms at 320 Hz, in the same test). While it's hidden it adds nothing I could measure.
- Switching the audio output uses an undocumented Windows API, because there's no public one.
  If an update breaks it, only that button stops working.

## Build it

You need Windows 10 or 11, [Rust](https://rustup.rs), and the Visual Studio Build Tools with
the C++ tools and a Windows SDK.

```powershell
cargo run --release
cargo test
```

`cargo run --release --example probe -- check` tests the real app. It takes over the pointer
and part of the screen for a few seconds. The other modes are listed in
`examples/probe/main.rs`.

For the installer, do a release build, then run [Inno Setup 6](https://jrsoftware.org/isinfo.php)
on `installer/float.iss`.

[BRIEF.md](BRIEF.md) is the original plan, and [design/prototype.html](design/prototype.html) is the
design it follows. Open the prototype in a browser to try the notch on any computer.

Float is a small for-fun project, built with a lot of help from Claude Code.

## Licence

MIT, see `LICENSE`. The bundled font, Hanken Grotesk, is under the SIL Open Font License in
`assets/fonts/OFL.txt`.
