# Benchmarks

Everything here was measured on one PC, so treat it as a sample and not a verdict.
Repeat it on yours with `bench\run.ps1` (this engine) or `bench\versus.ps1` (side by side).

**PC:** Ryzen 5 5600X, RTX A2000, 16 GB, one 2560x1440 60 Hz monitor, Windows 11 build 26300.
**Date:** 24 December 2026.

## Against frame-rust 3.1.0

[frame-rust](https://github.com/aliumutidiz/frame-rust) is another open-source engine written
in Rust, and it does far more than this one: Wallpaper Engine scenes, web pages, Live2D,
playlists and Linux. This compares only the thing both do.

Both played the same 1080p, 30 fps H.264 clip, one at a time, in alternating order. Both
decoded it on the graphics card, and frame-rust reported 30 fps with no dropped frames.

| Playing, 4 runs of 8 s each | This engine | frame-rust |
|---|---|---|
| Processor | **0.19%** (0.14 to 0.24) | 0.36% (0.26 to 0.43) |
| Graphics card | **13.8%** (13.1 to 14.3) | 16.0% (15.7 to 16.6) |
| Working set | 74 MB (60 to 79) | **63 MB** (60 to 64) |
| Private memory | **164 MB** | 225 MB |
| Graphics memory | **67 MB** | 148 MB |

| Asleep behind a maximised window, 2 runs of 10 s each | This engine | frame-rust |
|---|---|---|
| Processor | 0 to 0.03% | 0.06 to 0.09% |
| Graphics card | 0% | 0% |
| Working set | 5 MB | 3 to 11 MB |
| Private memory | **147 MB** | 231 MB |
| Graphics memory | **49 MB** | 163 to 178 MB |

What this does not show:

- **No real difference in electricity.** The card drew 11.5 to 12.1 W with ours and 11.3 to
  12.1 W with frame-rust, against 10 W with neither. One of our runs read 17 W. The reading
  covers the whole card, and other programs were open.
- Only frame-rust's wallpaper process is counted. Its tray program is separate and adds a
  little. Ours is one process.
- One short clip, one monitor, one graphics card. Laptops with two GPUs may differ.
- Asleep, ours keeps its last frame on screen so it can come back without a flash.

- The comparison used a build from earlier the same day. Video playback has changed since only
  in how it picks colours, and measures the same: 0.17% processor and 13.2% graphics card.

## Against Lively Wallpaper 2.2.1

[Lively](https://github.com/lively-community/lively) is free and open source too, and does things this app doesn't, such as web
pages as wallpaper. This compares only video. Measured on 25 December 2026 with Wallwaker 0.3.0 and
Lively 2.2.1 (64-bit, its own settings). Both played the same 1080p, 30 fps H.264 clip, one app at a time, and
all of an app's programs are counted together.

| Playing, 3 runs of 6 to 7 s each | Wallwaker | Lively |
|---|---|---|
| Memory as Task Manager shows it | **32 MB** (32 to 32) | 146 MB (145 to 147) |
| Working set | **58 MB** (57 to 59) | 332 MB (324 to 346) |
| Private memory | **165 MB** (164 to 166) | 334 MB (333 to 334) |
| Graphics memory | **67 MB** | 222 MB |
| Processor | 0.14% (0.06 to 0.20) | 0.38% (0.30 to 0.54) |
| Graphics card | 14.2% (13.2 to 14.8) | 16.2% (13.7 to 19.3) |
| Programs running | 1 | 3 |

Behind a maximised window, Wallwaker used 0% of the processor, 0% of the graphics card and 2 MB in
Task Manager in all three runs. Lively also rests there: 0.05% and 0% in the one run we did.

- The processor and graphics card figures overlap between runs, so don't read much into them. Memory is the real difference.
- Task Manager's figure leaves out memory that programs share. Working set counts it once for each
  program, which makes Lively's three programs look bigger than they are.

## Each kind of wallpaper

`bench\run.ps1`, release build, one run of 7 s each at 2560x1440.

| Wallpaper | Processor | Graphics card | Working set | Private memory | Graphics memory |
|---|---|---|---|---|---|
| Moonlit lake (rain) | 0.05% | 2.1% | 24 MB | 145 MB | 72 MB |
| Golden valley (light rays) | 0.06% | 2.6% | 23 MB | 146 MB | 72 MB |
| Winter cabin (snow) | 0.07% | 2.6% | 24 MB | 146 MB | 72 MB |
| Aurora (scene) | 0.11% | 2.0% | 24 MB | 111 MB | 39 MB |
| Deep field (scene) | 0.13% | 3.3% | 24 MB | 111 MB | 39 MB |
| 1080p H.264 video, 30 fps | 0.17% | 13.2% | 60 MB | 200 MB | 102 MB |
| Asleep | 0% | 0% | 3 MB | 124 MB | 41 MB |

These vary with what the graphics card is doing. An hour later the same three pictures took 4.1
to 5.9% of it, with the card at 375 to 470 MHz, and 46 to 48 MB of working set. Its power draw
was 15 to 18 W. Compare two versions only by running them in turn, as we did for this one: the
version before it took 4.3 to 7.0% in the same minute.

## Definitions

- **Processor:** share of the whole chip, as in Task Manager.
- **Graphics card:** the busiest engine type. For video that is the decoder. It rises when the
  card lowers its clock speed, so compare only runs made the same way.
- **Working set:** memory in RAM now. Both apps hand it back to Windows while asleep.
- **Memory as Task Manager shows it:** the private working set, memory in RAM now that no other program shares.
- **Private memory:** everything the process has reserved, in RAM or not. This is harder to
  make look good, so it is the fairer memory figure.
