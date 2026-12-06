# Micasa image viewer

> **A lightning-fast, Picasa-like image viewer built with Rust.**

English · [简体中文](README.md)

I spent years using the extracted **Picasa Photo Viewer** — double-click, image, done. Almost no interface. But it has problems with image display: wrong colours on CMYK files, slow with huge images, and no extra detail when you zoom in. So I'm building my own in Rust: keep what made it feel light, fix the rest.

The name comes from **mi casa** ("my home" in Spanish). Photos should live in your folders, not in someone's cloud account.

---

## Features

- **One exe, ~1 MB.** No third-party DLLs, no runtime. An optional installer adds Start Menu shortcuts, file associations and an uninstaller.
- **Opens instantly.** Fullscreen, blurred desktop behind the photo, image centred and not stretched to the edges.
- **Everything the OS can decode:** JPEG / PNG / TIFF / BMP / GIF / WebP / HEIC and more, with EXIF orientation applied.
- **SVG / SVGZ:** built-in renderer for simple vector files: path / rect / circle / ellipse / line / polyline / polygon, viewBox, transforms and opacity. Simple class/id/tag selectors in `<style>` are supported (no pseudo-classes, @media, var() or full cascade). Text, gradients and filters are ignored.
- **GIF / APNG animation:** plays automatically, pauses when unfocused/minimized, honours the loop count, and keeps playing after zoom.
- **Multi-page TIFF:** use the arrow keys to turn pages; the current page is shown in the title.
- **Big images don't blow up memory.** Decoded at display resolution, not at source resolution.
- **Zoom follows the cursor.** When you stop, a higher-resolution decode fades in.
- **Two modes:** fullscreen and window. Double-click the title strip to switch; the window supports Aero Snap.
- **Bottom filmstrip:** optional. Collapses to a thick line at the bottom; slides out when the mouse approaches the bottom edge, wheel scrolls horizontally, click to switch.
- **Smart opening:** large images fit; small images enlarge by 2×/3×/4× without exceeding fit; very small images get a floor of 20% of the fit long side. Format-agnostic, with integer nearest-neighbour scaling for pixel icons.
- **Details panel:** docks on the right and shrinks the image; shows an RGB histogram, file info, camera/lens/exposure metadata, with GPS hidden by default. Click ⓘ or press `I` to toggle.
- **Single instance.** Opening another photo reuses the existing window.

## Install

Run `MicasaSetup-0.1.0.exe`. It installs to `C:\Program Files\Micasa` by default, creates a Start Menu shortcut, and optionally a desktop shortcut.

The installer registers Micasa in Open with and Default Apps. Windows 10/11 does not allow an installer to change the default silently; after installation, set Micasa as the default in Default Apps (there is a shortcut on the last wizard page).

Uninstall from Settings → Apps → Installed apps → Micasa, or the Uninstall Micasa shortcut in the Start Menu. You can keep `%APPDATA%\micasa\settings.ini` when uninstalling.

## Usage

Double-clicking `micasa.exe` without arguments opens the system Open Image dialog.

```cmd
micasa.exe "D:\Photos\example.jpg"
```

You can also drag and drop an image onto `micasa.exe`.

| Input | Action |
|---|---|
| Wheel | Zoom at cursor (switchable to paging in Settings; Ctrl+wheel always zooms) |
| Drag (zoomed) | Pan, with rubber-band edges |
| Double-click image | Toggle the smart/fit base and 100% |
| Click image | Show / hide the overlay |
| Click outside image | Toggle window / fullscreen |
| Double-click title strip | Fullscreen |
| Drag title strip | Move window |
| ← / → | Previous / next image |
| R / Shift+R | Rotate 90° CW / CCW |
| 0 / 1 | Fit / 100% |
| I | Toggle the details panel |
| F11 | Window / fullscreen |
| Esc | Close menus / panels layer by layer, then the app |

## Settings

Click the three-dot menu in the top-right: **Settings / Language (中文 / English) / About**. Changes in Settings apply immediately:

| Setting | Options |
|---|---|
| Transparent background | None / light checker / dark checker / solid black / solid white |
| Image animations | Follow system / on / off (only open, close and paging; preview→main and refine crossfades stay) |
| Browsed formats | JPEG / PNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP (WebP animation / HEIC / AVIF need system extensions and are off by default; hover the i icon after a format for Store install links) |
| Toolbar auto-hide | 1 s / 2.5 s / 5 s / never |
| Wheel action | Zoom / paging |
| Wrap navigation | On / off |
| Always show navigation bar | On / off (off by default; the bottom filmstrip still reveals when the mouse approaches the bottom) |
| Details open by default | Open the panel on launch; manual close only affects the current session |
| Zoom on open | Smart / fit / 100% |
| Fullscreen background | Blurred desktop / solid black |

Settings are stored in `%APPDATA%\micasa\settings.ini`. A `micasa.ini` next to the exe takes priority (portable mode).

WebP / HEIC / AVIF require system extensions. The app shows an install prompt with a Store button when a codec is missing.

**WebP / WebP animation**

- Search for **WebP Image Extension** (Microsoft) in the Microsoft Store
- Static and animated WebP are separate toggles; animated WebP currently shows its first frame
- Or open <https://apps.microsoft.com/detail/9PG2DK419DRG>
- Or run `winget install --id 9PG2DK419DRG --source msstore`
- Restart micasa after installing

**HEIC / AVIF**

- HEIC: **HEIF Image Extension**, usually plus **HEVC Video Extension**; the prompt offers both buttons
- AVIF: **AV1 Video Extension**; the prompt opens its Store page
- Restart micasa after installing
- Restart micasa afterwards

## Build

Rust stable with the MSVC toolchain:

```bash
cargo build --release --target x86_64-pc-windows-msvc
```

The binary is `target/x86_64-pc-windows-msvc/release/micasa.exe`. It links the CRT statically, so no Visual C++ runtime is required.

Cross-compiling from Linux works with [`cargo-xwin`](https://github.com/rust-cross/cargo-xwin):

```bash
cargo xwin build --release --target x86_64-pc-windows-msvc
```

Optional installer (requires NSIS):

```bash
./scripts/build-installer.sh
```

The output is `dist/MicasaSetup-<version>.exe`.

## Under the hood

Native Win32 + Direct2D + DirectComposition, with decoding through the Windows Imaging Component (WIC). No Electron, no .NET, no third-party GUI toolkit.

- Rendering: D3D11 + DXGI composition swap chain + Direct2D 1.1
- Decoding: WIC on a dedicated thread; EXIF orientation applied on the CPU
- Background: a blurred desktop snapshot in fullscreen; system acrylic in window mode

## Status

Early. It works, but features and polish are still landing. Issues are welcome.

## License

MIT. See [LICENSE](LICENSE).
