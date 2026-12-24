# WallCraft

**Bring any picture to life on your Windows desktop.** Free, open source, no account, no ads, no tracking.

![The library: a moonlit lake in the rain, with the same picture shown in every mood](docs/images/app.jpg)

Drop in a photo or a piece of art. It works out which parts are near and which are far, so
the picture gets real depth as your mouse moves. Then pick a mood: rain, storm, snow, mist,
golden hour, fireflies, lantern light. Distant rain falls behind the trees and
close rain in front of them. There is no editor to learn.

![Six wallpapers: rain on a lake, sunrise, snowfall, rain on glass, fireflies and an aurora](docs/images/moods.jpg)

> **Early days.** This is a first version, tested on one Windows 11 PC. There is no signed
> release yet. The name may change.

## What it does

- **Living pictures** from JPG, PNG, WebP and BMP: depth, weather, light and music reactions
- **Video wallpapers**: MP4, MOV, MKV, WebM, AVI and WMV, decoded by your graphics card when it
  can. What plays depends on the codecs Windows has installed
- **GIFs**, converted once to video so they stop costing processor time
- **Scenes** drawn live by the graphics card: aurora, deep field, ridgeline, neon rain, silk
- **A different wallpaper on each monitor**
- **A library** with favourites, collections and search
- **Everything stays on your PC.** The one download is the depth model (99 MB), and it asks first

## Built to disappear

The part that runs all day is one small native program. The library window is a separate
program that exists only while it is open.

The wallpaper stops completely when windows cover the desktop, a game is full screen, the PC
is locked, the display is off, or battery saver is on. It waits for Windows to tell it
something changed, so it does not wake up to check.

Measured on a Ryzen 5 5600X with an RTX A2000 at 2560x1440, release build, 24 December 2026:

| Wallpaper | Processor | Graphics card | Memory (working set) |
|---|---|---|---|
| Living pictures | 0.1% | 0.5 to 2.3% | 46 to 49 MB |
| Scenes | 0.1% | 2.7 to 3.9% | 50 MB |
| 1080p H.264 video, 30 fps | 0.2% | 13% (video decoder) | 84 MB |
| Asleep | 0% | 0% | 5 MB |

These are short runs of about six seconds each on one PC. Processor use is a share of the
whole chip, as in Task Manager. The graphics figure moves around because the card lowers its
clock speed when it has little to do. Private memory is higher, 109 to 200 MB, and part of
that is the graphics driver. While asleep, most of the memory goes back to Windows. Run `bench\run.ps1` to repeat it on yours.

## Compared with others

Wallpaper Engine, Lively Wallpaper and frame-rust all do things this does not, such as web
wallpapers and playlists, and Wallpaper Engine has a huge workshop and a scene editor. If you
want those, use them.

Playing the same 1080p video on the same PC, this engine used about half the processor time of
frame-rust 3.1.0, and less private and graphics memory. frame-rust had the smaller working set,
and power draw was about the same. The full tables and their limits are in
[docs/BENCHMARKS.md](docs/BENCHMARKS.md). We have not measured Wallpaper Engine or Lively.

## Build it

You need Windows 10 or 11, [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cargo build --profile quick -p lw-engine -p lw-app
target\quick\lw-app.exe
```

`tools\package.ps1` builds the installer, and also needs [Node.js](https://nodejs.org).

The engine can be scripted too. In PowerShell, pipe `status` somewhere so it waits for the answer:

```powershell
lw-engine status | ConvertFrom-Json
lw-engine apply moonlit-lake
lw-engine pause
```

## How it works

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains the design, the reasons behind it and
the roadmap. In short: Rust, Direct3D 11 and DirectComposition for drawing, Media Foundation
for video, and [Depth Anything V2 Small](https://github.com/DepthAnything/Depth-Anything-V2)
(Apache-2.0) for depth, run once per picture on your own processor.

## Licence

[GPL-3.0-or-later](LICENSE). The starter pictures were made for this project.
