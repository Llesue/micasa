<p align="center">
  <img src="assets/micasa-logo.svg" alt="Micasa" width="420">
</p>

# Micasa image viewer

> A lightweight, native, full-screen image viewer with no toolbar.

English · [简体中文](README.md)

## Why Micasa

I used the extracted **Picasa Photo Viewer** for years: double-click an image, look at it, close it. Almost no interface in the way. I always liked that.

But Picasa is old: wrong colours on CMYK files, slow with huge images, no real detail when you zoom in, no SVG / APNG / HEIC / AVIF, and plenty of small problems on high-DPI and multi-monitor setups. I tried some Picasa-like open-source viewers too, but most were surprisingly large, surprisingly slow to start, and packed with features I never used.

I wanted something simple: full screen, no toolbar, opens instantly, zoom follows the cursor, modern formats, correct colours, one exe. That became Micasa.

The name is Spanish **mi casa** ("my home"). Photos should live in your folders, not in someone else's cloud account.

### How it differs from common viewers

This is a positioning comparison, not a complete specification sheet. Sizes and features vary by version, plugins and system extensions; check each project's official documentation for details.

**Basics**

| Software | Positioning | Size class | Portable | Open source |
|---|---|---|---|---|
| **Micasa** | Minimal full-screen, open and view | About 1.2 MB | Yes | Yes (MIT) |
| Picasa Photo Viewer | The direct inspiration: minimal viewing (discontinued) | Small (extracted build) | Extracted build | No |
| void Image Viewer | By the Everything author; lightweight and fast | About 0.4 MB | Yes | Yes (MIT) |
| ImageGlass | Modern general-purpose viewer | Tens of MB | Yes | Yes (GPL) |
| IrfanView | Classic utility viewer | A few MB + plugins | Yes | No |
| XnView MP | Broad format coverage | Tens of MB | Yes | No |
| 2345 Image Viewer | Chinese general image viewer/manager | About 15–20 MB | No | No |
| JPEGView | Tiny minimal viewer | About 1 MB | Yes | Yes (GPL) |
| Windows Photos | Built-in system viewer | Part of Windows | No | No |

**Formats and features**

| Software | Modern formats | RAW | 360° panorama | Huge-image tile cache |
|---|---|---|---|---|
| **Micasa** | WIC (extension required) | Embedded preview only | Yes | Yes |
| Picasa Photo Viewer | Legacy formats | Limited | — | — |
| void Image Viewer | WebP / GIF | — | — | — |
| ImageGlass | WIC / plugins | Plugins/extensions | — | — |
| IrfanView | Plugins | Plugins | — | — |
| XnView MP | Built-in / plugins | Full | — | — |
| 2345 Image Viewer | Built-in (RAW / PSD included) | Supported | — | — |
| JPEGView | Basic formats | — | — | — |
| Windows Photos | System extensions | Limited | — | — |

> “—” means no equivalent capability or not a focus of that viewer.
> “WIC (extension required)” means Windows built-in or Microsoft Store codecs, not codecs bundled with Micasa. JPEG / PNG / GIF / APNG / TIFF / BMP use built-in Windows support; WebP / HEIC / AVIF need their extensions, and Micasa offers a Store prompt when one is missing.
> Picasa Photo Viewer was discontinued in 2016; this row refers to the standalone extracted build.
> void Image Viewer here means the original voidtools build; the community fork adds LibRaw RAW support and is a different build.
> 2345 Image Viewer is a Chinese distribution; its installer may include promotional/bundled options, so check the install steps. Format and feature support are subject to its official documentation.

Micasa follows Picasa Photo Viewer's “double-click and view, almost no interface” idea, while adding modern formats, CMYK/ICC colour, panorama viewing and a huge-image tile cache.

Micasa is not trying to cover every professional format. It focuses on: **one exe, no runtime, fast startup, correct CMYK colour, plus a tile cache for huge images and panorama viewing**. If you need full RAW editing, library management or video playback, another tool is a better fit.

![Micasa screenshot: full-screen CMYK image with the details panel](assets/screenshot.jpg)

## Features

- **One exe, ~1 MB.** No third-party DLLs, no runtime. Static CRT, so no Visual C++ redistributable.
- **Full screen, no toolbar.** Only a floating capsule and a bottom filmstrip; they fade away when the mouse is idle.
- **Opens immediately.** A preview frame appears first, then the image is decoded at the size actually displayed.
- **Large folders do not delay the first frame.** Folder lists are cached locally; the first frame only decodes the current image, while a background scan fills in the filmstrip and arrow navigation.
- **Loading feedback:** main image, crops at any zoom, refine, rotation and 100% large-image loads show the loading animation; loads under 150 ms stay silent.
- **Modern formats:** JPEG / PNG / APNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP / HEIC / AVIF (depends on system codecs).
- **RAW preview:** shows the camera's embedded JPEG preview for CR2 / CR3 / NEF / ARW / RAF / DNG / ORF / RW2 / PEF and more; no RAW decoding or demosaicing. RAW files are not tracked in folders by default; enable them in Settings.
- **360° panorama:** 2:1 equirectangular images enter panorama mode automatically in window or fullscreen; on entry it drifts slowly in a direction chosen from the filename hash and stops only on drag, click or wheel; drag to look around, wheel to change FOV, `P` or the menu exits, and a 360° badge appears in the top-right; double-click toggles between 75° and 35° FOV.
- **Correct colours:** CMYK goes through Little CMS with the embedded ICC profile; CMYK TIFF is no longer mistaken for BGRA and rendered black; EXIF orientation is applied.
- **Bounded memory for huge images:** base for fit and a fixed-budget per-level tile pyramid when zoomed in (3 low-priority background workers, about 192 MB GPU budget adaptively scaled by VRAM pressure, storing only the levels required by the current LOD; cache-worthy large images are decoded once by an independent background builder into the disk tile cache, and online tile workers read only the disk cache). A 100 MP JPEG uses about 90–100 MB at fit and stays within the tile budget when zoomed in.
- **Large-image panning and continuous zoom:** tile requests decode directly at the mip resolution needed by the current LOD (floor/ceil levels) and drawing blends the two adjacent levels by fractional weight, so 50% uses the 1/2 layer, 25% the 1/4 layer and 75% blends continuously instead of letting the GPU minify full-resolution textures into noise or visible sharpness steps. The GPU stores only levels needed by the active viewport/ring, with per-level LRU eviction where **active entries are never evicted** (preventing low-zoom evict/re-request twitch loops); below the base-sharp threshold the tile layer hides while keeping its cache. Scheduling uses strict tiers — **visible viewport (coarser level first for coverage, then finer) → forward ring in the drag direction → remaining outer ring**; visible tiles can preempt ring workers and the pending-upload queue is ordered by visibility. Drag direction comes from actual drag velocity. Cache-worthy large images are decoded once by an independent background builder into the disk tile cache (memory guard, cancellable on navigation), and online workers then read only that cache; each tile fades in independently over 160 ms ease-out with per-frame redraws. Double-click fit→100% prefetches the target viewport and fades the high-res layer as a batch instead of showing blur then snapping sharp.
- **Subtle zoom/pan feel:** a short conservative pan inertia after release (about 0.1 s exponential decay, at most ~90 DIP, interruptible at any time); wheel/keyboard zoom smooths in log space without overshoot and honours disabled system animations.
- **Neighbour preview prefetch:** once the current image is stable and idle, a low-priority worker prefetches lightweight previews of the previous/next images (separate 2-entry LRU, about ≤24 MB extra, no setting). The first arrow key/page turn can show the placeholder immediately and upgrade to base; long-press navigation still skips previews and hard-cuts from the second image.
- **Zoom follows the cursor.** Wheel and keyboard zoom around the anchor; double-click zooms in to 100% around the cursor, and returning to the fit/base view smoothly recentres without a two-stage jump; both large and small images can be dragged freely, with no forced recentring; maximum 8×fit / 150%.
- **Rotation:** writes only EXIF orientation; already-decoded images rotate in memory, so huge files do not wait for a re-decode; rotate buttons hide when unsupported.
- **Printing:** Ctrl+P or the print button in the capsule, single image/current page, system print dialog, A4/Letter/PDF, aspect-fit and centred.
- **Temporary pin:** a pin button sits before the print button in the window-mode capsule. When Always on top is off it pins temporarily; when on it temporarily unpins; click again to restore. This does not write to settings, and fullscreen is always on top.
- **Narrow-window adaptation:** below 560 DIP wide, the capsule hides the details button and the details panel is not shown; below 440 DIP wide, the bottom filmstrip is hidden. Both return when the window is widened (scaled by DPI).
- **Circular magnifier:** hold `Shift` to show only the crosshair; click to pin it and show a 100% magnified view beside it. The circle marks the sampled area. Clicking again while Shift is held re-pins it; after releasing Shift, the next click or drag dismisses it. Fixed magnification; the wheel does not change it.
- **Background modes:** Acrylic / Glass / Image blur / Solid; Acrylic by default. Window and fullscreen share the same mode.
  - **Acrylic:** on Windows 11 22H2+ uses a Windows.UI.Composition backdrop blur for live desktop blurring with a fine noise layer; colour and opacity control the tint layer's colour and coverage (brightness), defaulting to black at 70%; noise strength and blur strength are adjustable, defaulting to 20% / 50%. It keeps blurring and updating live when unfocused instead of falling back to grey or black, and falls back to an opaque version of the chosen colour under high contrast, battery saver, or when system transparency is disabled. Windows 10 1809+ / Windows 11 21H2 use the classic system acrylic (live blur; blur radius is fixed by the system, so the blur slider is hidden; colour, opacity and noise are overlaid by the app). Older systems or unavailable system APIs fall back to Glass automatically.
  - **Glass:** fully self-drawn screenshot blur with adjustable blur strength (default 30%); hidden by default when Acrylic is available, and revealed as a debugging option with `F2`; when Acrylic is unavailable, Background settings show Glass / Image blur / Solid directly and fall back to Glass automatically, with colour, opacity and blur mapped to the Glass settings, and `F2` is ignored. Dragging or resizing fades the background to black over 200 ms; dropping refreshes the desktop outside the window in a low-resolution virtual-desktop buffer, crops the area behind the window and fades back in over 200 ms, without capturing itself or flashing the window. Colour and colour-layer opacity default to black at 70%.
  - **Image blur:** uses the current image itself to build a low-resolution blurred backdrop filling the background, with only one blur-strength slider (default 50%; the minimum matches the previous 15% strength) and fixed darkening; window and fullscreen both follow the current image and page changes.
  - **Solid:** black by default, with dark presets (black / charcoal / navy / forest / purple / brown) plus a custom HSV picker; opacity defaults to 70%, and translucency shows the desktop directly.

- **GIF / APNG / animated WebP:** streaming decode shows the first frame immediately and plays while the background decodes subsequent frames in order (about 4 frames read-ahead, never blocking the UI). If total frame bytes exceed budget it switches to a bounded frame ring and re-streams from the file when looping back; pauses when unfocused/minimized, honours loop counts and keeps playing after zoom. SVG/SVGZ have input size and decompression caps.
- **Huge-image tile cache:** progressive JPEG, large TIFF and static PNG files build a 1024 px tile cache on the first 100% decode; later crops read only nearby tiles, and the next fit open uses a cached base image. Alpha PNG and RGBA TIFF use lossless PNG tiles to preserve transparency. Building runs with at most 2 EcoQoS background workers, prioritises the current hot region, waits about 650 ms of idle before filling the rest and aborts on navigation; the in-memory tile LRU is capped at 64 MB and `used` timestamps are written at most once per 10 minutes per entry. Entries invalidate by source file and are removed after 7 days unused or above 2 GB; `settings.ini` learns `cache_ms_mp_*` / `cache_trigger_ms` per machine.
- **Details panel:** two-column label/value layout with name, path and created time; long names and paths wrap; the histogram is 2:1 and section headings are clearer. EXIF/properties load on a background thread with `(path, generation, dimensions)` key validation, so rapid navigation only shows correct info for the final image; the histogram is computed on demand and the static panel is cached off-screen so animations/zoom no longer relayout text every frame.
- **Background work and power:** bounded caches for text layouts/icons/gradients/brushes; Glass desktop capture and blur refresh asynchronously with cross-fade; the settings window shares the main D3D11/D2D device; scan/thumbnail/details/prefetch/tile workers use EcoQoS tiers and coalescing queues; low-memory notifications trim caches and pause prefetch; minimize/focus loss releases GPU caches; the timer drops to 5 Hz and ends 1 ms precision while idle, returning to full refresh for animations/drag/loading.
- **Settings persistence:** dragging sliders/colour pickers previews live without writing to disk, then commits once on mouse-up/action/close; INI writes are atomic (temp file + replace) with an 800 ms fallback; setting changes are dirty-checked per category so sliders no longer trigger folder rescans, cleared thumbnails or forced filmstrip recentring.
- **Multi-page TIFF:** use the arrow keys to turn pages.
- **SVG / SVGZ:** built-in lightweight renderer for path / rect / circle / ellipse / line / polyline / polygon, viewBox, transform, opacity and simple CSS.
- **Single instance:** opening another image reuses the existing window.
- **Chinese / English UI**, **portable mode**, **fully local**, **MIT licensed**.

## Install

### Option 1: MSI installer (recommended)

Download `Micasa-1.0.0-x64.msi` and double-click it. It installs to `C:\Program Files\Micasa` and creates a Start Menu shortcut.

The wizard lets you choose:

- **Desktop shortcut:** off by default
- **Image file associations:** registers Micasa in Open with and Windows Default Apps; on by default
- **HEIC / AVIF associations:** off by default; requires the HEIF / HEVC / AV1 codecs
- **CR2 association:** off by default; registers the embedded-preview viewer only, not full RAW decoding

Windows 10/11 does **not** let an installer silently change the default viewer. After installation, set Micasa as the default in **Settings → Apps → Default apps**; the finish page reminds you.

Uninstall from **Settings → Apps → Installed apps → Micasa**, or from the Start Menu. Uninstalling keeps `%APPDATA%\micasa\settings.ini`.

> The installer and exe are currently unsigned, so SmartScreen may warn about an unknown publisher. Choose **More info → Run anyway**, or verify the download with `SHA256SUMS-1.0.0.txt`.

### Option 2: Portable ZIP

Download `Micasa-1.0.0-portable-x64.zip` and extract it to a **writable** folder (not `Program Files`).

The ZIP contains an **empty `micasa.ini`**. When Micasa sees that file next to the exe it enters portable mode: all settings are written to `micasa.ini` instead of `%APPDATA%`. Keep that ini next to the exe for a true portable install; delete it to go back to `%APPDATA%\micasa\settings.ini`.

The portable build does not write to the registry and does not register file associations. To use Open with:

1. Right-click an image → **Open with** → **Choose another app**
2. Choose **More apps** → **Look for another app on this PC**
3. Select `micasa.exe`

You only need to browse for it the first time; afterwards Micasa appears in the Open with list. You can also drag an image onto `micasa.exe` or the window.

If you want Micasa in Default Apps and Open with with full file associations, use the MSI.

### Requirements

- Windows 10 / 11, x64
- WebP / HEIC / AVIF require the corresponding Microsoft Store codecs; Micasa does not bundle them

## Usage

Running `micasa.exe` with no arguments opens the system Open Image dialog; cancelling exits.

```cmd
micasa.exe "D:\Photos\example.jpg"
```

You can also drag an image onto the window or the exe.

### Shortcuts

| Input | Action |
|---|---|
| Wheel | Zoom at cursor (switchable to paging in Settings; Ctrl+wheel always zooms) |
| Drag | Pan; works for both large and small images, no forced recentring |
| Double-click image | Toggle the smart/fit base and 100%; returning to fit/base recentres smoothly |
| Click image | Show / hide the overlay |
| Click outside image | Toggle window / fullscreen |
| Double-click title strip | Fullscreen |
| Drag title strip | Move the window |
| ← / → | Previous / next image; holding accelerates and switches instantly from the second image; waits for the current frame before continuing |
| ↑ / ↓ | Zoom in / out (1.1× per step, anchored at the viewport centre) |
| P | Exit / re-enter 360° panorama (2:1 images enter automatically) |
| Shift (hold) | Show the magnifier crosshair and sample circle; click to pin it and show a 100% magnified view; click again while held to re-pin; click/drag after release to dismiss |
| R / Shift+R | Rotate 90° CW / CCW (writes EXIF orientation; buttons hide when unsupported) |
| Ctrl+P | Print the current image / page |
| 0 / 1 | Fit / 100% |
| I | Toggle the details panel |
| F1 | Open / close keyboard shortcuts |
| F11 | Window / fullscreen |
| F2 | Debug: show / hide the Glass background option |
| Esc | Close menus / panels layer by layer, then the app |

### Settings

Click the three-dot menu in the top-right: **Settings / Keyboard shortcuts / Language (中文 / English) / About**; printing is in the capsule. Settings opens in a separate draggable window that can be moved outside the viewer and does not dim the main window; changes apply immediately. Press `F2` to show or hide the Glass debug option.

| Setting | Options |
|---|---|
| Transparent background | None / light checker / dark checker / solid black / solid white |
| Image animations | Follow system / on / off (GIF / APNG / animated WebP) |
| Background | Acrylic / Image blur / Solid, Acrylic by default. Glass is hidden unless F2 is pressed for debugging while Acrylic is available (debug or selected Glass shows Acrylic / Glass / Image blur / Solid); when Acrylic is unavailable, Glass / Image blur / Solid are shown directly and Glass is used automatically |
| Colour (Acrylic / Glass / Solid) | Dark presets (black / charcoal / navy / forest / purple / brown) + custom HSV picker; black by default |
| Opacity (Acrylic / Glass / Solid) | Slider, default 70%; for Acrylic it controls the tint layer's coverage (brightness), for Glass how much the colour layer covers the blurred backdrop, for Solid how much it covers the desktop |
| Noise (Acrylic) | Slider, default 20%; 0% disables it, higher values add more grain |
| Blur (Acrylic / Glass / Image blur) | Slider, default 50% for Acrylic, 30% for Glass and 50% for Image blur; for Acrylic it controls the live blur radius (only adjustable on the Win11 22H2+ WUC path; hidden on Windows 10 classic acrylic), for Glass the screenshot blur strength, for Image blur the blur strength of the current-image backdrop (minimum matches the previous 15% strength); for Acrylic and Glass 0% means no blur |
| Browsed formats | JPEG / PNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP / RAW preview; WebP animation / HEIC / AVIF need system extensions; RAW is off by default. Formats whose extensions are installed and usable no longer show the `i` hint icon; HEIC requires both HEIF + HEVC |
| Large-image cache | Automatic; `settings.ini` learns `cache_auto` / `cache_trigger_ms` / `cache_ms_mp_*` from measured decode time. `cache_trigger_ms=0` caches anything above the pixel floor. Cache building is deferred above 65% CPU or when memory is low |
| Toolbar auto-hide | 1 s / 2.5 s / 5 s / never |
| Wheel action | Zoom / paging |
| Wrap navigation | On / off |
| Always show navigation bar | On / off |
| Details open by default | Open the panel on launch |
| Remember window size and position | On / off; on by default. Remembers the windowed size, position and maximized state, and restores it when leaving fullscreen |
| Always on top | On / off; off by default. Keeps the main window above other windows in windowed mode; the capsule pin button toggles it temporarily |
| Zoom on open | Smart / fit / 100% |

Settings are stored in `%APPDATA%\micasa\settings.ini`; portable mode uses `micasa.ini` next to the exe.

### WebP / HEIC / AVIF

These formats rely on Microsoft Store codecs; Micasa does not bundle them:

- **WebP:** search for **WebP Image Extension** in the Microsoft Store, or <https://apps.microsoft.com/detail/9PG2DK419DRG>
- **HEIC:** requires **HEIF Image Extension**, usually plus **HEVC Video Extension**
- **AVIF:** requires **AV1 Video Extension**

When a codec is missing, the app shows an install prompt with a Store button. Restart Micasa after installing.

## Format support

### Supported

| Format | Notes |
|---|---|
| JPEG / JPG / JPE / JFIF | DCT scaled decoding; at fit only a small image near the viewport is decoded; CMYK + ICC through lcms2 |
| PNG | Through WIC; common 8-bit / 16-bit input (converted by WIC) |
| APNG | Built-in decoder; 8-bit grayscale / RGB / palette / RGBA, non-interlaced; falls back to static PNG when unsupported |
| GIF | Static and animated; animation frames are cached in memory |
| BMP | Through WIC; uncompressed, so large files cost I/O and memory |
| TIFF / TIF | Multi-page TIFF supported; CMYK TIFF uses the actual WIC output format and no longer renders black; 100% crop works for rotated images |
| RAW (CR2 / CR3 / NEF / NRW / ARW / SR2 / SRF / RAF / DNG / ORF / RW2 / RWL / PEF / SRW) | Shows only the camera's embedded JPEG preview; no full RAW decoding, demosaicing or RAW editing; rotation is not offered for RAW previews. A clear message appears when no preview is available. RAW is not tracked in folders by default |
| ICO | Supported; pixel icons use integer nearest-neighbour scaling |
| JPEG XR / JXR / WDP / HDP | Depends on the system WIC codec |
| DDS | Depends on the system WIC codec |
| SVG / SVGZ | Built-in lightweight renderer; see limitations |
| WebP | Static through the system extension; animations autoplay when WIC exposes multiple frames, with durations read from ANMF |
| HEIC / HEIF | Through the system extension; requires HEIF + HEVC |
| AVIF | Through the system extension; requires AV1 |

### Unsupported or likely to struggle

- **Full RAW** (sensor data from any RAW format): **not supported.** Only the embedded JPEG preview written by the camera is read. LibRaw would add size, dependencies and maintenance for a feature that does not fit a lightweight viewer.
- **Video** (MP4 / MOV / WebM etc.): not supported. Video playback is a different product.
- **PSD / AI / EPS / PDF:** not supported. These are editing/document formats, not image viewing formats.
- **SVG text, gradients, filters, @media, pseudo-classes, var(), full CSS cascade:** not supported. The built-in renderer covers the common icon/illustration subset; a full SVG/CSS engine would be larger than the viewer itself.
- **10-bit / HDR / wide-gamut output:** currently sRGB 8-bit; CMYK is converted to sRGB. The D2D/DXGI HDR and wide-gamut pipeline is complex and still out of scope for 1.0.0.
- **BigTIFF, tiled TIFF, some professional TIFFs:** support depends on WIC and is not guaranteed; adding libtiff would increase size.
- **Very large PNG / TIFF / BMP:** WIC usually decodes the full frame, so multi-GB files may be very slow or run out of memory.
- **Very large GIF / APNG / animated WebP:** all animation frames are read and cached, so multi-GB animations will likely exhaust memory.
- **Very large JPEG:** fit uses DCT 1/8 decoding and memory is usually bounded, but the compressed bitstream still has to be entropy-decoded; a 1 GB JPEG may take tens of seconds. DCT goes no lower than 1/8, so a 65535 px JPEG still decodes to 8192 px at 1/8.
- **100% crop on multi-page TIFF:** falls back to the full base to keep page handling correct. Rotated images are supported.

### Why these trade-offs

Most of the “no” is about **size and complexity**:

- No bundled HEIF / AVIF / WebP codecs; use Windows Store extensions and keep the exe around 1 MB.
- No RAW / video / PDF decoders; each adds several MB to tens of MB and new security surface; CR2 reads only the embedded JPEG preview.
- No full SVG/CSS engine; it would be larger than the whole viewer.
- No library, database or persistent thumbnail cache; folder lists are cached locally and thumbnails stay in memory for the current folder. The huge-image tile cache is disposable acceleration data, not a thumbnail library. This is a viewer, not a Picasa replacement; INI settings are enough.
- No HDR / wide-gamut / 10-bit output; get sRGB and CMYK right first.

## Why it is fast and small

### Technical choices

- **Rust + the `windows` crate:** direct Win32, no GUI framework. Release uses `opt-level = "z"`, fat LTO, `codegen-units = 1`, `strip`, `panic = "abort"`.
- **Static CRT:** no VC++ runtime. lcms2 and flate2 are linked statically too.
- **D3D11 + DXGI + Direct2D + DirectComposition:** drawing, scaling, alpha, transitions and text are GPU work.
- **WIC:** system image decoding on a dedicated worker thread; preview frame first, then base, then a viewport crop when zoomed in.
- **Custom UI:** no HTML/Electron/Qt/.NET. The overlay, filmstrip and settings panel are D2D drawings.
- **Single instance with a named mutex:** opening another image just wakes the existing window.
- **INI settings:** no SQLite, no database, no background indexing.

### Huge images: base + viewport crop

A conventional viewer decodes the full image to BGRA; 100 MP is about 400 MB. Micasa does this instead:

1. **Base**: decode only to viewport size. JPEG uses WIC DCT scaled decoding (1/8, 1/4, 1/2).
2. **Crop**: at 100%, decode only the visible area plus about a 35% margin and draw it over the base.
3. **Tile cache**: after the first 100% decode of a huge image, split it into 1024 px tiles; later far pans read nearby tiles instead of re-decoding the whole image.
4. **Release**: when returning to fit, or when the viewport covers most of the image, release the crop; release the temporary full-image buffer after tiling.
5. **Free pan**: dragging is not clamped to the image/screen edges; position comes from the anchor and the drag.

Measured with a 15685×6443 JPEG:

```text
fit:  about 90–100 MB (base only, no full-image re-decode)
100%: about 130–150 MB (base + viewport crop, depending on screen size)
```

### Rendering details

- Per-monitor DPI V2; multi-monitor fullscreen; window position/size/maximized state restored when leaving fullscreen. With “Remember window” enabled it also persists across launches.
- Background: Acrylic (Windows 11 22H2+ uses live Windows.UI.Composition backdrop blur + fine noise; Windows 10 1809+ / Windows 11 21H2 use WCA classic acrylic with a fixed system blur; tint colour/opacity default black 70%, stays active when unfocused, opaque-colour fallback under high contrast/battery saver/transparency off) / Glass (virtual desktop downscaled to 1/8 as a base buffer; refreshes avoid the window rectangle, then crop and box-blur; no WDA; colour/opacity default black 70%, blur strength default 30%; quick drags finish black-out before swapping the backdrop) / Image blur (current image downscaled to 192 px long side, two box-blur passes scaled by the blur slider, cover-filled and darkened; one blur slider only, default 50%) / Solid (dark presets or custom + opacity default 70%).
- Transparent images: checkerboard drawn by a GPU bitmap brush.
- Closing the window calls `TerminateProcess` directly to avoid hangs in D3D/DComp/DLL detach.

### Known limitations

- Installer and exe are unsigned; SmartScreen may warn.
- Windows 10/11 x64 only.
- WebP / HEIC / AVIF depend on system codecs.
- No full RAW decoding (embedded JPEG preview only), video, PSD/AI/PDF, library management or image editing.
- 360° panorama textures decode at 4096 long side by default; 8K sources are downsampled, and very large sources are not tiled yet.
- SVG supports a common subset only.
- Very large PNG/TIFF/animations are limited by WIC and memory; very large JPEGs by entropy-decoding time.
- The installer wizard is in English; the application itself supports Chinese and English.

## Build

Rust stable with the MSVC toolchain:

```bash
cargo build --release --target x86_64-pc-windows-msvc
```

The binary is `target/x86_64-pc-windows-msvc/release/micasa.exe`.

Cross-compiling from Linux works with [`cargo-xwin`](https://github.com/rust-cross/cargo-xwin):

```bash
BUILD_HOST=your-build-host ./scripts/build-remote.sh build --release
```

### Portable ZIP

Requires Python 3 (used to create the ZIP):

```bash
./scripts/build-portable.sh
```

Output: `dist/Micasa-<version>-portable-x64.zip` with the exe, empty `micasa.ini`, README, LICENSE, third-party notices and release notes.

### MSI

The MSI is built on Windows with WiX 3.14:

```powershell
# Install WiX 3.14, or set WIX to the WiX directory
.\scripts\build-msi.ps1
```

Output: `dist/Micasa-<version>-x64.msi`.

## License

MIT, see [LICENSE](LICENSE). Third-party components and licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Feedback

Issues are welcome: bugs, format compatibility, performance and UI details.

For an image that will not open or is slow, please include:

- Windows version / screen resolution
- Format, pixel dimensions and file size
- Whether the WebP / HEIF / HEVC / AV1 extensions are installed
- Steps to reproduce; a sample image if possible

Micasa has no telemetry and never uploads files or usage data.
