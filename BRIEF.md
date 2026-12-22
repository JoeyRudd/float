# Float: build brief

A floating dynamic notch for Windows desktops, written in native Rust.
Status: design approved 22 Dec 2026. No app code written yet.

## Design reference

- `design/prototype.html`: open in any browser. This is the source of truth for look and behaviour.
- `design/*.jpg`: open notch, settings, light theme, in-game overlay.
- Online copy (private): https://claude.ai/artifact/Ukc3DPNdxNyg7CAJNLDs4Y, board "B. Float, refined". Ignore the other boards.

If this brief and the prototype disagree, follow the prototype, except for FPS, which is not drawn yet.

## Goals, in order

1. Lowest RAM and CPU use. Targets to measure, not results: under 30 MB RAM, near 0% CPU when hidden.
2. OLED friendly.
3. Useful on a desktop. No battery feature.
4. Customizable.
5. Restrained design that does not look generated.

## Stack

- Rust with the `windows` crate. Direct2D and DirectWrite for drawing, DirectComposition for animation.
- No Tauri, WebView or Electron.
- Redraw only on change. Prefer Windows events to polling. Read PC stats only while they are visible.
- Hanken Grotesk 500/600, bundled with the app (check its licence file is included).

## Notch shapes

Pixels at 100% scale. Top margin 8, centred. Size setting: 0.88, 1, 1.15.

| State | Main shape (w x h, radius) | Extra shapes |
|---|---|---|
| Playing | 216 x 36, r18 | Timer 64 x 36, gap 6, if running |
| Timer only | 72 x 36, r18 | |
| Idle clock | 68 x 36, r18 | |
| Idle PC load | 196 x 36, r18 | |
| Volume | 248 x 36, r18 | Output switch 36 x 36, gap 6 |
| Mic | 132 x 36, r18 | |
| File drop | 264 x 72, r24 | |
| Open | 472 x 112, r24 | Two bubbles 132 x 52, r20, gap 8 |

Album art fills the full height of the left end. Clicks in the gaps must reach the app behind.

## Motion

- 0.4 s, cubic-bezier(.25, 1.18, .4, 1), about 1% overshoot. Fast is 0.2 s. Off is instant.
- Old content fades in 0.08 s, then new content fades in over 0.16 s.
- Respect the Windows setting that turns animations off.

## Behaviour

- Opens after 140 ms of hover, or on click if chosen. Closes 260 ms after leaving. Esc closes.
- Volume, mic and file events show for about 1.6 s, then return to the previous state. They stay while the pointer is over them.
- Scrolling over the notch changes volume.
- With nothing playing: hide (default), clock or PC load. The top edge brings it back.
- OLED: after about 5 s without a change, text dims to 55%. Position shifts by 1-2 px every few seconds in the prototype; use a much slower interval in the app.

## Colour

| Theme | Notch | Text | Muted text | Track |
|---|---|---|---|---|
| Black (default) | #000000 | #e6e5e2 | #96948f | #2b2a28 |
| Dark grey | #222221 | #f0efec | #aaa8a2 | #42413e |
| Light | #ffffff | #1b1b1a | #65635e | #dddcd8 |

Accent comes from album art by default, or Sand, Moss or Sky. Use it only for progress and the playing bars. Red means muted and nothing else.

## Features

- Music: title, artist, art, previous, play/pause, next, seek
- Volume, and switching between headphones and speakers
- Mic mute
- Timer
- PC load: CPU, GPU, RAM
- Clock
- File drop: hold a file, drag it out later
- Game overlay
- FPS counter (needs design): a bubble choice, plus an optional small in-game counter, off by default, dimmed and shifted for OLED

## Settings pages

Look, Contents, Behaviour, Screen care, Games. Changes apply at once and briefly open the notch to show the result. Shortcut is recorded by pressing keys; default Alt + `. Reject plain letters and Alt + F4. Include Start with Windows and Restore defaults.

## Game and anti-cheat rules

- Only an ordinary topmost window and `RegisterHotKey`.
- Never inject, hook graphics, read game memory, install a driver or use a low-level keyboard hook.
- One exception, being tried out: the FPS number may be drawn into a Vulkan game's own frames by the Vulkan layer in `layer/`, only in games on its list, and never in online games with anti-cheat. A window over a game upsets variable refresh rate at high refresh rates. The layer copies a picture in, and reads nothing from the game.
- FPS comes from Windows event tracing (ETW), as PresentMon does. It needs admin rights or Performance Log Users membership; ask only when FPS is turned on.
- Nothing shows in games until the shortcut is pressed, unless the FPS counter is on.
- No promise can be made for every anti-cheat. Exclusive fullscreen may hide the overlay; recommend borderless.

## Known risks

- Windows has no public API for switching the default audio output. The usual method (`IPolicyConfig`) is undocumented and could break. Isolate it so failure only disables that button.
- A visible overlay may add display delay in games. Measure it.
- No temperatures: CPU readings usually need a driver.

## Build order

1. Native window, shapes, animation, hover, click-through gaps, game shortcut. Placeholder content. Measure RAM and CPU.
2. Real music, volume, mic, PC load, clock.
3. Timer, file drop, settings window, FPS (design it first).
4. Multiple monitors, display scaling, more games, installer.

Step 1 is done when it runs on the PC, matches the prototype's motion, passes clicks through the gaps, opens over a borderless game, and has recorded RAM and idle CPU numbers.

## Starting prompt for the new chat

> Read BRIEF.md and open design/prototype.html. Build step 1 only, in this folder. Test it on this PC and report real RAM and idle CPU numbers.
