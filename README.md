# Float

A little floating notch for your Windows desktop, a bit like the iPhone's Dynamic Island.
It's a small for-fun project in Rust, built with a lot of help from Claude Code.

![Float open, with music, the clock and PC load](design/screenshot-open.png)

## What it does

- Shows what's playing, with previous, play/pause, next and seek
- Shows volume when it changes, and switches between headphones and speakers
- Mutes the mic
- Runs a timer
- Holds files you drop on it, so you can drag them out somewhere else
- Shows a clock and CPU, GPU and RAM use
- Lets you pick what goes in it: the two bubbles (or none), which PC readings, and what pops up
- Opens over borderless games with a shortcut
- Stays on your main monitor, or follows the one you're using

Music works with any app that reports to the Windows media controls, such as Spotify or a
browser tab.

![Float closed, with a song playing and a timer](design/screenshot-playing.png)

## Use it

Get `float-setup.exe` from the releases page. It installs for your account only. Float isn't
signed, so Windows may warn about an unknown publisher.

Hover over the notch or press `Alt` + `` ` `` to open it, and `Esc` to close it. Scroll over it
to change the volume. Closing the window leaves Float in the tray. Right click the tray icon
for the timer, settings and Quit.

Float only remembers where dropped files are, until it quits. It never copies or moves them.

## Known problems

- While it's open over a game it can upset variable refresh rate (VRR). It does on my PC at
  1440p 320 Hz.
- Use borderless in games. In exclusive fullscreen, opening the notch can knock the game out of
  fullscreen. It did with my DirectX 11 test game.
- While it's open over a borderless game, frames reach the screen about 3 ms later (9.2 ms
  instead of 6.1 ms at 320 Hz, in the same test). While it's hidden it adds nothing I could measure.
- Switching the audio output uses an undocumented Windows API, because there's no public one.
  If an update breaks it, only that button stops working.

## How it works

It uses the Windows APIs directly, with no Electron or web view. Two parts worth a look:

- Windows' own compositor plays the animations, so Float does no work per frame.
- One window draws the notch and a second, invisible one takes the mouse. The second is cut to
  the exact shapes on screen, so clicks in the gaps reach the app behind.

On my PC (Ryzen 5 7600, RX 9070 XT) it used 9 to 15 MB of RAM, or 23 MB with the window open,
and close to 0% CPU. Those are single 9 second samples from 22 December 2026, and don't count
work done by the Windows compositor.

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

`BRIEF.md` is the original plan, and `design/prototype.html` is the design it follows.

## Licence

MIT, see `LICENSE`. The bundled font, Hanken Grotesk, is under the SIL Open Font License in
`assets/fonts/OFL.txt`.
