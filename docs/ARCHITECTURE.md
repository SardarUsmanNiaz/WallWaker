# Architecture

> The display name lives in `crates/core/src/brand.rs` and `tauri.conf.json`. Crates and
> binaries use the neutral prefix `lw` (live wallpaper) so a rename is cheap.

## What we are building

A free, open-source live wallpaper app for Windows 10 and 11. The hook: **drop in
any picture and it comes alive** (depth, rain, snow, light, mouse and music
reactions) with no editor to learn. The entry ticket: it must cost almost nothing
to run, and we publish how we measured that.

Not goals: an effects editor with layers and timelines, ads, accounts, telemetry.

## Processes

| Process | Lifetime | Job |
|---|---|---|
| `lw-engine` | always on | Draws wallpapers, tray icon, decides when to sleep |
| `lw-app` | only while its window is open | Library, import, tweaking, settings |

They share files on disk and talk over a named pipe. Closing the app really
closes it: no UI toolkit or browser runtime stays in memory.

## Crates

- `lw-core`: data model, config, library, pipe protocol, visibility maths. No GPU
  code, so nearly all of it can be unit tested.
- `lw-render`: the renderer. Runs on one thread and draws to any window handle.
  The engine uses it on the desktop and the app uses it for its live preview, so
  what you preview is exactly what you get.
- `lw-engine`: desktop attachment, tray, power and visibility events, pipe server.
- `lw-depth`: estimates a depth map for a picture and paints what near things hide. Only
  the app links it.

## Decisions

**Direct3D 11 + DirectComposition, not wgpu, mpv or a browser.** wgpu would be
nicer to write but brings a second shader compiler and a heavier D3D12 or Vulkan
runtime into the process that never exits. mpv and Chromium bring much larger runtimes. Shaders
are compiled to bytecode at build time, so no compiler ships in the engine.

**Expensive work happens once, at import.** Depth estimation is a neural network,
but it runs a single time per picture and leaves two images behind: the depth
map, and a second layer. The engine only ever samples those textures.

**Two layers, so edges don't smear.** Moving a picture by its depth tears it wherever
something near stands in front of something far. The usual fix stretches the picture
across the tear. Instead, `layers.rs` first snaps the depth map to the picture's own
outlines, then continues the background inwards behind every near thing. The shader
shows that second layer where the first one tears. It also marks open sky as depth 0,
which is how clouds can move without the hills moving with them.

**Sleeping is driven by events, not polling.** Window events tell us when to
recompute how much of each monitor's desktop is actually visible. If nothing is
visible the render thread blocks on a kernel object with no timeout. After a
short while asleep it also releases textures and decoders. The last frame stays
on screen, so coming back never flashes.

**Prefer the low-power GPU** on machines that have two.

**Video goes through Media Foundation** with hardware decoding and the GPU's video
processor. No codecs are bundled.

**UI is Tauri with plain HTML, CSS and JS.** No Node build step. The window is
transparent and `lw-render` draws the selected wallpaper straight onto it, behind the
page, so the preview is the real thing at full size. The controls take their colours
from the wallpaper and fade out when you stop to look.

**Discover uses Wallhaven's public API, and nothing else.** It needs no key, its rules allow
apps like this one, and it only ever asks for family-friendly pictures. MoeWalls, Pexels and
Unsplash either block or forbid downloads from wallpaper apps, so live wallpaper sites open in the
browser and `downloads.rs` notices what was saved. A picture being looked at is an ordinary
wallpaper marked `trying`: every mood, slider and depth map works on it, but the library and the
engine's playlist leave it out until it is kept.

**Clips are rendered, not recorded.** Saving a video draws each frame at its exact time
and hands it to the H.264 encoder in Windows. The last second is blended into the one
before the start, so it loops.

**Video colours follow the file's labels** (BT.601 or BT.709, limited or full range) and
are guessed from the height only when there are none.

## Desktop attachment

Windows has two layouts, and we support both:

- *Classic* (Windows 10, Windows 11 up to 23H2): after message `0x052C`, Explorer
  creates a `WorkerW` window behind the icons. We become its child.
- *Raised* (Windows 11 24H2 and later): `Progman` has `WS_EX_NOREDIRECTIONBITMAP`,
  and the icons and `WorkerW` are both its children. We become a layered child of
  `Progman`, ordered between them.

When Explorer restarts it destroys our windows; we listen for `TaskbarCreated` and
rebuild.

## Roadmap

1. **Foundation**: engine, sleeping, multi-monitor, tray, living pictures, video,
   GIF, library app, benchmarks.
2. **Sharing**: saved clips and wallpapers that take turns are done. Next: single-file
   wallpaper packages and schedules.
3. **Web wallpapers** in an isolated process, and Wallpaper Engine video/web import.
4. **Community gallery**, signed installer, translations.
