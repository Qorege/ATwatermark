# ATwatermark

Portable Windows tool to losslessly watermark batches of images with independent settings and live previews for **Landscape** (`W ≥ H`) and **Portrait** (`H > W`) photos.

![ATwatermark Preview](assets/preview.jpg)

## Download

Download the standalone portable executable from [GitHub Releases](https://github.com/Qorege/ATwatermark/releases/latest) — no installation required.

## Features

- **Portable Single-File Executable**: Standalone `ATwatermark.exe` with embedded UI and icons.
- **Drag & Drop + Native Pickers**: Drag files or folders directly onto the batch zone, or drop watermark files directly onto the Landscape / Portrait watermark boxes.
- **Output Modes**:
  - **Compress** (Default, `70%` quality): Smaller files with adjustable quality — saves opaque images as optimized JPEG and transparent images as max-compressed PNG.
  - **Original Q100**: Keeps original formats with JPEG saved at quality `100` (`4:4:4` chroma subsampling) and EXIF/ICC preserved; PNG/WebP/TIFF/BMP remain lossless.
  - **Lossless**: Preserves full resolution, EXIF orientation, ICC color profiles, and pixel accuracy (PNG/WebP/TIFF/BMP remain in their native lossless format; JPEG/GIF inputs output as lossless PNG).
  - **WebP Lossless**: Saves all outputs as lossless VP8L WebP.
- **Dedicated Landscape & Portrait Workflows**:
  - Separate watermark selection (supports PNG, SVG, WebP, JPG, TIFF, BMP).
  - Automatic fallback: if only a Landscape or only a Portrait watermark is set, the other orientation automatically uses that watermark and its options.
  - Live canvas previews for 1 Landscape image and 1 Portrait image (with `< / >` paging and an `×` exclude button to remove any photo from the batch).
  - Independent icon-only placement controls (`Center`, `Top`, `Bottom`, `Top Left`, `Top Right`, `Bottom Left`, `Bottom Right`).
  - Independent **Opacity** (default `100%`) and **Size** (default `Fit Width / 100%`) controls.
- **Flexible Output Destination**:
  - Automatically creates an `ATwatermark` subfolder inside each source image's directory by default, with a **Landscape / Portrait folders** checkbox (checked by default) to organize outputs into `Landscape` and `Portrait` subfolders.
  - Optional **Replace original files** checkbox (unchecked by default) to overwrite source files directly in place.
- **Processing Overlay & Abort**: Dims and locks the interface during batch processing with an animated progress indicator and a **Stop / Abort** button.
- **Auto-Update**: Checks GitHub Releases on startup and prompts to download, replace the executable in place, and relaunch when a newer version is available.
- **Completion Notification**: Displays an in-app notification with a direct **Open Output Folder** action plus a Windows desktop notification when finished.

## Building from Source

Prerequisites: [Rust](https://www.rust-lang.org/) (MSVC toolchain on Windows).

```powershell
cargo build --release
```

The standalone portable executable will be built at `target/release/ATwatermark.exe`.
