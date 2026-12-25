use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::codecs::webp::WebPEncoder;
use image::{ColorType, DynamicImage, ImageEncoder, ImageFormat, ImageReader, Rgba, RgbaImage};
use img_parts::{ImageEXIF, ImageICC};
use jpeg_encoder::{ColorType as JpegColorType, Encoder as JpegEncoder, SamplingFactor};
use resvg::{tiny_skia, usvg};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

const OUTPUT_FOLDER_NAME: &str = "ATwatermark";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    Landscape,
    Portrait,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Center,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    OriginalQ100,
    Lossless,
    Compress,
    WebpLossless,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScannedImage {
    pub path: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub orientation: Orientation,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewImageResult {
    pub orig_width: u32,
    pub orig_height: u32,
    pub data_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WatermarkInfo {
    pub path: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub data_url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OrientationConfig {
    pub watermark_path: String,
    pub placement: Placement,
    pub opacity: f32,
    pub size_percent: f32,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct BatchRequest {
    pub output_mode: OutputMode,
    #[serde(default)]
    pub compress_quality: Option<u8>,
    #[serde(default)]
    pub replace_original: bool,
    #[serde(default = "default_true")]
    pub categorize_by_orientation: bool,
    pub images: Vec<String>,
    pub landscape: Option<OrientationConfig>,
    pub portrait: Option<OrientationConfig>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessedFileMap {
    pub input_path: String,
    pub output_path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchResult {
    pub processed: usize,
    pub skipped: usize,
    pub replaced: bool,
    pub aborted: bool,
    pub errors: Vec<String>,
    pub output_dirs: Vec<String>,
    pub output_files: Vec<ProcessedFileMap>,
}

#[derive(Clone, Default)]
pub struct ImageMetadata {
    pub icc: Option<Vec<u8>>,
    pub exif: Option<Vec<u8>>,
}

pub enum WatermarkAsset {
    Raster(RgbaImage),
    Svg(usvg::Tree, u32, u32),
}

impl WatermarkAsset {
    pub fn load(path: &Path) -> Result<Self, String> {
        let ext = ext_lower(path);
        if ext == "svg" || ext == "svgz" {
            let data = fs::read(path).map_err(|e| format!("Failed to read SVG: {e}"))?;
            let mut opt = usvg::Options {
                resources_dir: path.parent().map(|p| p.to_path_buf()),
                ..usvg::Options::default()
            };
            opt.fontdb_mut().load_system_fonts();
            let tree = usvg::Tree::from_data(&data, &opt)
                .map_err(|e| format!("Failed to parse SVG watermark: {e}"))?;
            let size = tree.size();
            let w = size.width().round().max(1.0) as u32;
            let h = size.height().round().max(1.0) as u32;
            Ok(WatermarkAsset::Svg(tree, w, h))
        } else {
            let (img, _) = decode_oriented_image(path)?;
            Ok(WatermarkAsset::Raster(img.to_rgba8()))
        }
    }

    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            WatermarkAsset::Raster(img) => (img.width(), img.height()),
            WatermarkAsset::Svg(_, w, h) => (*w, *h),
        }
    }

    pub fn render_at_size(&self, target_w: u32, target_h: u32) -> Result<RgbaImage, String> {
        let target_w = target_w.max(1);
        let target_h = target_h.max(1);
        match self {
            WatermarkAsset::Raster(src) => {
                if src.width() == target_w && src.height() == target_h {
                    return Ok(src.clone());
                }
                resize_rgba_lanczos(src, target_w, target_h)
            }
            WatermarkAsset::Svg(tree, _, _) => {
                let mut pixmap = tiny_skia::Pixmap::new(target_w, target_h)
                    .ok_or_else(|| "Failed to allocate SVG raster buffer".to_string())?;
                let orig = tree.size();
                let sx = target_w as f32 / orig.width().max(1.0);
                let sy = target_h as f32 / orig.height().max(1.0);
                resvg::render(
                    tree,
                    tiny_skia::Transform::from_scale(sx, sy),
                    &mut pixmap.as_mut(),
                );
                Ok(premultiplied_pixmap_to_rgba(pixmap))
            }
        }
    }
}

pub fn ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn is_supported_image_ext(path: &Path) -> bool {
    matches!(
        ext_lower(path).as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "tif" | "tiff" | "tga" | "gif" | "qoi" | "ico"
    )
}

pub fn is_supported_watermark_ext(path: &Path) -> bool {
    is_supported_image_ext(path) || matches!(ext_lower(path).as_str(), "svg" | "svgz")
}

pub fn read_exif_orientation(path: &Path) -> u32 {
    let Ok(file) = File::open(path) else {
        return 1;
    };
    let mut reader = BufReader::new(file);
    let Ok(exif) = exif::Reader::new().read_from_container(&mut reader) else {
        return 1;
    };
    match exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY) {
        Some(field) => match field.value.get_uint(0) {
            Some(v @ 1..=8) => v,
            _ => 1,
        },
        None => 1,
    }
}

pub fn apply_exif_orientation(img: DynamicImage, orientation: u32) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

pub fn scan_paths(paths: &[PathBuf]) -> Vec<ScannedImage> {
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();

    for p in paths {
        if p.is_dir() {
            for entry in WalkDir::new(p)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    if e.file_type().is_dir() {
                        let name = e.file_name().to_string_lossy();
                        !name.eq_ignore_ascii_case(OUTPUT_FOLDER_NAME)
                    } else {
                        true
                    }
                })
                .flatten()
            {
                if entry.file_type().is_file() && is_supported_image_ext(entry.path()) {
                    let key = entry.path().to_string_lossy().to_ascii_lowercase();
                    if seen.insert(key) {
                        candidates.push(entry.path().to_path_buf());
                    }
                }
            }
        } else if p.is_file() && is_supported_image_ext(p) {
            let key = p.to_string_lossy().to_ascii_lowercase();
            if seen.insert(key) {
                candidates.push(p.clone());
            }
        }
    }

    let mut results = Vec::with_capacity(candidates.len());
    for path in candidates {
        if let Some(info) = probe_image(&path) {
            results.push(info);
        }
    }
    results.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    results
}

pub fn probe_image(path: &Path) -> Option<ScannedImage> {
    let (raw_w, raw_h) = match imagesize::size(path) {
        Ok(sz) if sz.width > 0 && sz.height > 0 => (sz.width as u32, sz.height as u32),
        _ => {
            let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
            reader.into_dimensions().ok()?
        }
    };

    let exif_orient = read_exif_orientation(path);
    let (width, height) = if matches!(exif_orient, 5..=8) {
        (raw_h, raw_w)
    } else {
        (raw_w, raw_h)
    };

    let orientation = if width >= height {
        Orientation::Landscape
    } else {
        Orientation::Portrait
    };

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());

    Some(ScannedImage {
        path: path.to_string_lossy().to_string(),
        name,
        width,
        height,
        orientation,
    })
}

pub fn decode_oriented_image(path: &Path) -> Result<(DynamicImage, ImageMetadata), String> {
    let raw_bytes = fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let exif_orient = read_exif_orientation_from_bytes(&raw_bytes);
    let mut meta = extract_metadata(&raw_bytes);

    let reader = ImageReader::new(Cursor::new(&raw_bytes))
        .with_guessed_format()
        .map_err(|e| format!("Unsupported format for {}: {e}", path.display()))?;
    let img = reader
        .decode()
        .map_err(|e| format!("Failed to decode {}: {e}", path.display()))?;

    let oriented = apply_exif_orientation(img, exif_orient);
    if exif_orient != 1 {
        if let Some(ref mut exif_data) = meta.exif {
            reset_exif_orientation_to_one(exif_data);
        }
    }
    Ok((oriented, meta))
}

fn read_exif_orientation_from_bytes(bytes: &[u8]) -> u32 {
    let mut cursor = Cursor::new(bytes);
    let Ok(exif) = exif::Reader::new().read_from_container(&mut cursor) else {
        return 1;
    };
    match exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY) {
        Some(field) => match field.value.get_uint(0) {
            Some(v @ 1..=8) => v,
            _ => 1,
        },
        None => 1,
    }
}

fn extract_metadata(bytes: &[u8]) -> ImageMetadata {
    let Ok(Some(dyn_img)) = img_parts::DynImage::from_bytes(bytes.to_vec().into()) else {
        return ImageMetadata::default();
    };
    ImageMetadata {
        icc: dyn_img.icc_profile().map(|b| b.to_vec()),
        exif: dyn_img.exif().map(|b| b.to_vec()),
    }
}

pub fn reset_exif_orientation_to_one(exif_bytes: &mut [u8]) {
    let start = if exif_bytes.starts_with(b"Exif\0\0") {
        6
    } else {
        0
    };
    if exif_bytes.len() < start + 8 {
        return;
    }
    let tiff = &mut exif_bytes[start..];
    let little_endian = if &tiff[0..4] == b"II\x2A\x00" {
        true
    } else if &tiff[0..4] == b"MM\x00\x2A" {
        false
    } else {
        return;
    };

    let read_u16 = |buf: &[u8], off: usize| -> Option<u16> {
        let slice = buf.get(off..off + 2)?;
        Some(if little_endian {
            u16::from_le_bytes([slice[0], slice[1]])
        } else {
            u16::from_be_bytes([slice[0], slice[1]])
        })
    };
    let read_u32 = |buf: &[u8], off: usize| -> Option<u32> {
        let slice = buf.get(off..off + 4)?;
        Some(if little_endian {
            u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
        } else {
            u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]])
        })
    };

    let Some(ifd0_off_u32) = read_u32(tiff, 4) else {
        return;
    };
    let ifd0_off = ifd0_off_u32 as usize;
    let Some(entry_count) = read_u16(tiff, ifd0_off) else {
        return;
    };

    for i in 0..(entry_count as usize) {
        let entry_off = ifd0_off + 2 + i * 12;
        if entry_off + 12 > tiff.len() {
            break;
        }
        let Some(tag) = read_u16(tiff, entry_off) else {
            break;
        };
        let Some(field_type) = read_u16(tiff, entry_off + 2) else {
            break;
        };
        let Some(count) = read_u32(tiff, entry_off + 4) else {
            break;
        };
        if tag == 0x0112 && field_type == 3 && count == 1 {
            let val = if little_endian {
                1u16.to_le_bytes()
            } else {
                1u16.to_be_bytes()
            };
            tiff[entry_off + 8] = val[0];
            tiff[entry_off + 9] = val[1];
            break;
        }
    }
}

pub fn load_preview_data_url(path: &Path, max_edge: u32) -> Result<PreviewImageResult, String> {
    let (img, _) = decode_oriented_image(path)?;
    let orig_width = img.width();
    let orig_height = img.height();

    let preview_rgba = if orig_width.max(orig_height) > max_edge {
        let scale = max_edge as f64 / orig_width.max(orig_height) as f64;
        let dst_w = ((orig_width as f64) * scale).round().max(1.0) as u32;
        let dst_h = ((orig_height as f64) * scale).round().max(1.0) as u32;
        resize_rgba_lanczos(&img.to_rgba8(), dst_w, dst_h)?
    } else {
        img.to_rgba8()
    };

    let mut png_bytes = Vec::new();
    let encoder = PngEncoder::new_with_quality(&mut png_bytes, CompressionType::Fast, PngFilter::Sub);
    encoder
        .write_image(
            preview_rgba.as_raw(),
            preview_rgba.width(),
            preview_rgba.height(),
            ColorType::Rgba8.into(),
        )
        .map_err(|e| format!("Preview encode failed: {e}"))?;

    Ok(PreviewImageResult {
        orig_width,
        orig_height,
        data_url: format!("data:image/png;base64,{}", BASE64.encode(&png_bytes)),
    })
}

pub fn load_watermark_info(path: &Path) -> Result<WatermarkInfo, String> {
    if !is_supported_watermark_ext(path) {
        return Err("Unsupported watermark file format.".to_string());
    }
    let asset = WatermarkAsset::load(path)?;
    let (width, height) = asset.dimensions();

    // Render up to 1200px wide for fast, ultra-sharp live canvas previews
    let preview_w = width.min(1200).max(1);
    let preview_h = ((preview_w as f64) * (height as f64) / (width.max(1) as f64))
        .round()
        .max(1.0) as u32;
    let preview_rgba = asset.render_at_size(preview_w, preview_h)?;

    let mut png_bytes = Vec::new();
    let encoder = PngEncoder::new_with_quality(&mut png_bytes, CompressionType::Fast, PngFilter::Sub);
    encoder
        .write_image(
            preview_rgba.as_raw(),
            preview_rgba.width(),
            preview_rgba.height(),
            ColorType::Rgba8.into(),
        )
        .map_err(|e| format!("Watermark preview encode failed: {e}"))?;

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());

    Ok(WatermarkInfo {
        path: path.to_string_lossy().to_string(),
        name,
        width,
        height,
        data_url: format!("data:image/png;base64,{}", BASE64.encode(&png_bytes)),
    })
}

fn premultiplied_pixmap_to_rgba(pixmap: tiny_skia::Pixmap) -> RgbaImage {
    let w = pixmap.width();
    let h = pixmap.height();
    let mut raw = pixmap.take();
    for px in raw.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let a_u16 = a as u16;
            px[0] = (((px[0] as u16) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
            px[1] = (((px[1] as u16) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
            px[2] = (((px[2] as u16) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
        }
    }
    RgbaImage::from_raw(w, h, raw).expect("pixmap dimensions match buffer")
}

pub fn resize_rgba_lanczos(src: &RgbaImage, dst_w: u32, dst_h: u32) -> Result<RgbaImage, String> {
    let mut dst_image = RgbaImage::new(dst_w.max(1), dst_h.max(1));
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
        .use_alpha(true);

    let mut resizer = Resizer::new();
    resizer
        .resize(src, &mut dst_image, &options)
        .map_err(|e| format!("Resize failed: {e}"))?;

    Ok(dst_image)
}

pub fn compute_placement_coords(
    img_w: u32,
    img_h: u32,
    wm_w: u32,
    wm_h: u32,
    placement: Placement,
) -> (i64, i64) {
    let iw = img_w as i64;
    let ih = img_h as i64;
    let ww = wm_w as i64;
    let wh = wm_h as i64;

    match placement {
        Placement::Center => ((iw - ww) / 2, (ih - wh) / 2),
        Placement::Top => ((iw - ww) / 2, 0),
        Placement::Bottom => ((iw - ww) / 2, ih - wh),
        Placement::TopLeft => (0, 0),
        Placement::TopRight => (iw - ww, 0),
        Placement::BottomLeft => (0, ih - wh),
        Placement::BottomRight => (iw - ww, ih - wh),
    }
}

pub fn composite_watermark(
    base: &mut RgbaImage,
    wm: &RgbaImage,
    pos_x: i64,
    pos_y: i64,
    opacity: f32,
) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 {
        return;
    }

    let bw = base.width() as i64;
    let bh = base.height() as i64;
    let ww = wm.width() as i64;
    let wh = wm.height() as i64;

    let start_x = pos_x.max(0);
    let start_y = pos_y.max(0);
    let end_x = (pos_x + ww).min(bw);
    let end_y = (pos_y + wh).min(bh);

    if start_x >= end_x || start_y >= end_y {
        return;
    }

    for y in start_y..end_y {
        let wy = (y - pos_y) as u32;
        for x in start_x..end_x {
            let wx = (x - pos_x) as u32;
            let src = wm.get_pixel(wx, wy);
            if src[3] == 0 {
                continue;
            }
            let src_a = (src[3] as f32 / 255.0) * opacity;
            if src_a <= 0.0 {
                continue;
            }
            let dst = base.get_pixel_mut(x as u32, y as u32);
            if src_a >= 0.9999 && dst[3] == 255 {
                *dst = Rgba([src[0], src[1], src[2], 255]);
                continue;
            }

            let dst_a = dst[3] as f32 / 255.0;
            let inv_src_a = 1.0 - src_a;
            let out_a = src_a + dst_a * inv_src_a;
            if out_a <= 0.0 {
                *dst = Rgba([0, 0, 0, 0]);
                continue;
            }
            let blend = |sc: u8, dc: u8| -> u8 {
                let val = ((sc as f32) * src_a + (dc as f32) * dst_a * inv_src_a) / out_a;
                val.round().clamp(0.0, 255.0) as u8
            };
            *dst = Rgba([
                blend(src[0], dst[0]),
                blend(src[1], dst[1]),
                blend(src[2], dst[2]),
                (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
            ]);
        }
    }
}

pub fn resolve_output_extension(input_path: &Path, mode: OutputMode) -> String {
    let orig_ext = ext_lower(input_path);
    match mode {
        OutputMode::OriginalQ100 => match orig_ext.as_str() {
            "jpg" | "jpeg" => orig_ext,
            "png" | "webp" | "bmp" | "tif" | "tiff" | "tga" | "qoi" => orig_ext,
            _ => "png".to_string(),
        },
        OutputMode::Lossless => match orig_ext.as_str() {
            "png" | "webp" | "bmp" | "tif" | "tiff" | "tga" | "qoi" => orig_ext,
            _ => "png".to_string(),
        },
        OutputMode::Compress => "jpg".to_string(),
        OutputMode::WebpLossless => "webp".to_string(),
    }
}

fn image_has_transparency(img: &RgbaImage) -> bool {
    img.pixels().any(|p| p[3] < 255)
}

fn rgba_to_rgb_bytes(img: &RgbaImage) -> Vec<u8> {
    let mut rgb = Vec::with_capacity((img.width() as usize) * (img.height() as usize) * 3);
    for px in img.pixels() {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    rgb
}

static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn atomic_write_file(out_path: &Path, data: &[u8]) -> Result<(), String> {
    let parent = out_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let ext = ext_lower(out_path);
    let seq = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_name = if ext.is_empty() {
        format!(".atwm_tmp_{}_{seq}", std::process::id())
    } else {
        format!(".atwm_tmp_{}_{seq}.{ext}", std::process::id())
    };
    let tmp_path = parent.join(tmp_name);
    fs::write(&tmp_path, data).map_err(|e| format!("Failed writing {}: {e}", out_path.display()))?;
    if let Err(e) = fs::rename(&tmp_path, out_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Failed saving {}: {e}", out_path.display()));
    }
    Ok(())
}

pub fn save_watermarked_image(
    out_path: &Path,
    img: &RgbaImage,
    meta: &ImageMetadata,
    jpeg_quality: u8,
    png_best_compression: bool,
) -> Result<(), String> {
    let ext = ext_lower(out_path);
    let has_alpha = image_has_transparency(img);
    let w = img.width();
    let h = img.height();

    match ext.as_str() {
        "png" => {
            let mut buf = Vec::new();
            let comp = if png_best_compression {
                CompressionType::Best
            } else {
                CompressionType::Default
            };
            let mut encoder = PngEncoder::new_with_quality(&mut buf, comp, PngFilter::Adaptive);
            if let Some(ref icc) = meta.icc {
                let _ = encoder.set_icc_profile(icc.clone());
            }
            if has_alpha {
                encoder
                    .write_image(img.as_raw(), w, h, ColorType::Rgba8.into())
                    .map_err(|e| format!("PNG encode failed: {e}"))?;
            } else {
                let rgb = rgba_to_rgb_bytes(img);
                encoder
                    .write_image(&rgb, w, h, ColorType::Rgb8.into())
                    .map_err(|e| format!("PNG encode failed: {e}"))?;
            }
            if let Some(ref exif) = meta.exif {
                if let Ok(mut png_parts) = img_parts::png::Png::from_bytes(buf.clone().into()) {
                    png_parts.set_exif(Some(exif.clone().into()));
                    let mut final_buf = Vec::with_capacity(buf.len() + exif.len() + 32);
                    if png_parts.encoder().write_to(&mut final_buf).is_ok() {
                        buf = final_buf;
                    }
                }
            }
            atomic_write_file(out_path, &buf)
        }
        "webp" => {
            let mut buf = Vec::new();
            let mut encoder = WebPEncoder::new_lossless(&mut buf);
            if let Some(ref icc) = meta.icc {
                let _ = encoder.set_icc_profile(icc.clone());
            }
            if has_alpha {
                encoder
                    .write_image(img.as_raw(), w, h, ColorType::Rgba8.into())
                    .map_err(|e| format!("WebP lossless encode failed: {e}"))?;
            } else {
                let rgb = rgba_to_rgb_bytes(img);
                encoder
                    .write_image(&rgb, w, h, ColorType::Rgb8.into())
                    .map_err(|e| format!("WebP lossless encode failed: {e}"))?;
            }
            if meta.icc.is_some() || meta.exif.is_some() {
                if let Ok(mut webp_parts) = img_parts::webp::WebP::from_bytes(buf.clone().into()) {
                    if let Some(ref icc) = meta.icc {
                        webp_parts.set_icc_profile(Some(icc.clone().into()));
                    }
                    if let Some(ref exif) = meta.exif {
                        webp_parts.set_exif(Some(exif.clone().into()));
                    }
                    let mut final_buf = Vec::with_capacity(buf.len() + 128);
                    if webp_parts.encoder().write_to(&mut final_buf).is_ok() {
                        buf = final_buf;
                    }
                }
            }
            atomic_write_file(out_path, &buf)
        }
        "jpg" | "jpeg" => {
            let w16 = u16::try_from(w)
                .map_err(|_| "JPEG width exceeds 65535 limit; use Lossless PNG mode".to_string())?;
            let h16 = u16::try_from(h)
                .map_err(|_| "JPEG height exceeds 65535 limit; use Lossless PNG mode".to_string())?;
            let rgb = rgba_to_rgb_bytes(img);
            let mut buf = Vec::new();
            let q = jpeg_quality.clamp(10, 100);
            let mut encoder = JpegEncoder::new(&mut buf, q);
            encoder.set_sampling_factor(if q >= 95 {
                SamplingFactor::F_1_1
            } else {
                SamplingFactor::F_2_2
            });
            encoder.set_optimized_huffman_tables(true);
            if let Some(ref icc) = meta.icc {
                let _ = encoder.add_icc_profile(icc);
            }
            encoder
                .encode(&rgb, w16, h16, JpegColorType::Rgb)
                .map_err(|e| format!("JPEG encode failed: {e}"))?;

            if let Some(ref exif) = meta.exif {
                if let Ok(mut jpeg_parts) = img_parts::jpeg::Jpeg::from_bytes(buf.clone().into()) {
                    jpeg_parts.set_exif(Some(exif.clone().into()));
                    let mut final_buf = Vec::with_capacity(buf.len() + exif.len() + 32);
                    if jpeg_parts.encoder().write_to(&mut final_buf).is_ok() {
                        buf = final_buf;
                    }
                }
            }
            atomic_write_file(out_path, &buf)
        }
        _ => {
            let fmt = ImageFormat::from_extension(&ext).unwrap_or(ImageFormat::Png);
            let dyn_img = if has_alpha {
                DynamicImage::ImageRgba8(img.clone())
            } else {
                DynamicImage::ImageRgb8(image::DynamicImage::ImageRgba8(img.clone()).to_rgb8())
            };
            let mut buf = Vec::new();
            dyn_img
                .write_to(&mut Cursor::new(&mut buf), fmt)
                .map_err(|e| format!("Failed encoding {}: {e}", out_path.display()))?;
            atomic_write_file(out_path, &buf)
        }
    }
}

pub struct PreparedWatermark {
    pub asset: WatermarkAsset,
    pub config: OrientationConfig,
    pub cache: Mutex<HashMap<(u32, u32), Arc<RgbaImage>>>,
}

impl PreparedWatermark {
    pub fn from_config(cfg: &OrientationConfig) -> Result<Self, String> {
        let asset = WatermarkAsset::load(Path::new(&cfg.watermark_path))?;
        Ok(Self {
            asset,
            config: cfg.clone(),
            cache: Mutex::new(HashMap::new()),
        })
    }

    pub fn watermark_for_image(&self, img_w: u32) -> Result<(Arc<RgbaImage>, u32, u32), String> {
        let (orig_w, orig_h) = self.asset.dimensions();
        let pct = (self.config.size_percent as f64).clamp(1.0, 200.0);
        let target_w = ((img_w as f64) * (pct / 100.0)).round().max(1.0) as u32;
        let target_h = ((target_w as f64) * (orig_h as f64) / (orig_w.max(1) as f64))
            .round()
            .max(1.0) as u32;

        if let Ok(guard) = self.cache.lock() {
            if let Some(existing) = guard.get(&(target_w, target_h)) {
                return Ok((Arc::clone(existing), target_w, target_h));
            }
        }

        let rendered = Arc::new(self.asset.render_at_size(target_w, target_h)?);
        if let Ok(mut guard) = self.cache.lock() {
            guard.insert((target_w, target_h), Arc::clone(&rendered));
        }
        Ok((rendered, target_w, target_h))
    }
}

pub struct BatchJobItem {
    pub input_path: PathBuf,
    pub out_dir: PathBuf,
    pub stem: String,
    pub output_path: PathBuf,
    pub orientation: Orientation,
    pub replace_original: bool,
}

#[derive(Default)]
pub struct OutputPathAllocator {
    seen: Mutex<HashSet<String>>,
    reserved: HashSet<String>,
}

impl OutputPathAllocator {
    pub fn with_reserved(paths: &[String]) -> Self {
        let reserved = paths
            .iter()
            .map(|p| p.to_ascii_lowercase())
            .collect();
        Self {
            seen: Mutex::new(HashSet::new()),
            reserved,
        }
    }

    pub fn allocate(&self, out_dir: &Path, stem: &str, ext: &str, own_input: Option<&Path>) -> PathBuf {
        let mut guard = self.seen.lock().expect("allocator lock");
        let own_key = own_input.map(|p| p.to_string_lossy().to_ascii_lowercase());
        let mut candidate = out_dir.join(format!("{stem}.{ext}"));
        let mut suffix = 1usize;
        loop {
            let key = candidate.to_string_lossy().to_ascii_lowercase();
            let conflict_reserved = self.reserved.contains(&key)
                && own_key.as_deref() != Some(key.as_str());
            if !conflict_reserved && guard.insert(key) {
                return candidate;
            }
            candidate = out_dir.join(format!("{stem}_{suffix}.{ext}"));
            suffix += 1;
        }
    }
}

pub fn plan_batch_jobs(
    request: &BatchRequest,
) -> Result<(Vec<BatchJobItem>, usize, Vec<String>), String> {
    let allocator = if request.replace_original {
        OutputPathAllocator::with_reserved(&request.images)
    } else {
        OutputPathAllocator::default()
    };
    let mut jobs = Vec::new();
    let mut skipped = 0usize;
    let mut out_dirs_set = HashSet::new();
    let mut out_dirs = Vec::new();
    let has_any_watermark = request.landscape.is_some() || request.portrait.is_some();

    for raw in &request.images {
        let input_path = PathBuf::from(raw);
        let Some(scanned) = probe_image(&input_path) else {
            skipped += 1;
            continue;
        };

        if !has_any_watermark {
            skipped += 1;
            continue;
        }

        let parent = input_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let (base_out_dir, out_dir) = if request.replace_original {
            (parent.to_path_buf(), parent.to_path_buf())
        } else {
            let base = parent.join(OUTPUT_FOLDER_NAME);
            let target = if request.categorize_by_orientation {
                let orient_folder = match scanned.orientation {
                    Orientation::Landscape => "Landscape",
                    Orientation::Portrait => "Portrait",
                };
                base.join(orient_folder)
            } else {
                base.clone()
            };
            fs::create_dir_all(&target)
                .map_err(|e| format!("Failed creating output folder {}: {e}", target.display()))?;
            (base, target)
        };

        let dir_key = base_out_dir.to_string_lossy().to_ascii_lowercase();
        if out_dirs_set.insert(dir_key) {
            out_dirs.push(base_out_dir.to_string_lossy().to_string());
        }

        let stem = input_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("watermarked")
            .to_string();
        let ext = resolve_output_extension(&input_path, request.output_mode);
        let output_path = if request.output_mode == OutputMode::Compress {
            out_dir.join(format!("{stem}.{ext}"))
        } else {
            let own = request.replace_original.then_some(input_path.as_path());
            allocator.allocate(&out_dir, &stem, &ext, own)
        };

        jobs.push(BatchJobItem {
            input_path,
            out_dir,
            stem,
            output_path,
            orientation: scanned.orientation,
            replace_original: request.replace_original,
        });
    }

    Ok((jobs, skipped, out_dirs))
}

pub fn process_single_job(
    job: &BatchJobItem,
    wm: &PreparedWatermark,
    output_mode: OutputMode,
    compress_quality: u8,
    compress_allocator: Option<&OutputPathAllocator>,
) -> Result<PathBuf, String> {
    let (decoded, meta) = decode_oriented_image(&job.input_path)?;
    let mut base = decoded.to_rgba8();
    let (wm_img, wm_w, wm_h) = wm.watermark_for_image(base.width())?;
    let (pos_x, pos_y) = compute_placement_coords(
        base.width(),
        base.height(),
        wm_w,
        wm_h,
        wm.config.placement,
    );
    composite_watermark(&mut base, &wm_img, pos_x, pos_y, wm.config.opacity);

    let final_path = if output_mode == OutputMode::Compress {
        let ext = if image_has_transparency(&base) {
            "png"
        } else {
            "jpg"
        };
        if let Some(alloc) = compress_allocator {
            let own = job.replace_original.then_some(job.input_path.as_path());
            alloc.allocate(&job.out_dir, &job.stem, ext, own)
        } else {
            job.out_dir.join(format!("{}.{ext}", job.stem))
        }
    } else {
        job.output_path.clone()
    };

    let (jpeg_q, png_best) = match output_mode {
        OutputMode::Compress => (compress_quality.clamp(10, 100), true),
        _ => (100, false),
    };

    save_watermarked_image(&final_path, &base, &meta, jpeg_q, png_best)?;

    if job.replace_original {
        let in_key = job.input_path.to_string_lossy().to_ascii_lowercase();
        let out_key = final_path.to_string_lossy().to_ascii_lowercase();
        if in_key != out_key && final_path.exists() {
            let _ = fs::remove_file(&job.input_path);
        }
    }

    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("atwatermark_test_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn placement_math_all_seven_positions() {
        assert_eq!(compute_placement_coords(1920, 1080, 1920, 200, Placement::Center), (0, 440));
        assert_eq!(compute_placement_coords(1920, 1080, 1920, 200, Placement::Top), (0, 0));
        assert_eq!(compute_placement_coords(1920, 1080, 1920, 200, Placement::Bottom), (0, 880));
        assert_eq!(compute_placement_coords(1920, 1080, 400, 100, Placement::TopLeft), (0, 0));
        assert_eq!(compute_placement_coords(1920, 1080, 400, 100, Placement::TopRight), (1520, 0));
        assert_eq!(compute_placement_coords(1920, 1080, 400, 100, Placement::BottomLeft), (0, 980));
        assert_eq!(compute_placement_coords(1920, 1080, 400, 100, Placement::BottomRight), (1520, 980));
    }

    #[test]
    fn lossless_png_preserves_unwatermarked_pixels_bit_for_bit() {
        let dir = temp_dir("lossless");
        let base_path = dir.join("photo.png");
        let wm_path = dir.join("wm.png");

        let mut base = RgbaImage::new(200, 100);
        for (x, y, px) in base.enumerate_pixels_mut() {
            *px = Rgba([(x % 256) as u8, (y * 2 % 256) as u8, ((x + y) % 256) as u8, 255]);
        }
        base.save(&base_path).unwrap();

        let mut wm = RgbaImage::new(100, 20);
        for (x, _, px) in wm.enumerate_pixels_mut() {
            if x < 50 {
                *px = Rgba([255, 255, 255, 255]);
            } else {
                *px = Rgba([0, 0, 0, 0]); // transparent half
            }
        }
        wm.save(&wm_path).unwrap();

        let req = BatchRequest {
            output_mode: OutputMode::Lossless,
            compress_quality: None,
            replace_original: false,
            categorize_by_orientation: false,
            images: vec![base_path.to_string_lossy().to_string()],
            landscape: Some(OrientationConfig {
                watermark_path: wm_path.to_string_lossy().to_string(),
                placement: Placement::Top,
                opacity: 1.0,
                size_percent: 100.0,
            }),
            portrait: None,
        };

        let (jobs, skipped, out_dirs) = plan_batch_jobs(&req).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(jobs.len(), 1);
        assert_eq!(out_dirs.len(), 1);
        assert!(jobs[0].output_path.ends_with(Path::new("ATwatermark").join("photo.png")));

        let prep = PreparedWatermark::from_config(req.landscape.as_ref().unwrap()).unwrap();
        process_single_job(&jobs[0], &prep, req.output_mode, 82, None).unwrap();

        let out_img = image::open(&jobs[0].output_path).unwrap().to_rgba8();
        assert_eq!(out_img.dimensions(), (200, 100));

        // Top-left (0..100, 0..40) should be pure white watermark (scaled 2x width = 200x40, left half solid white)
        assert_eq!(out_img.get_pixel(10, 10), &Rgba([255, 255, 255, 255]));

        // Bottom half (y >= 50) must be 100% bit-for-bit identical to original
        for y in 50..100 {
            for x in 0..200 {
                assert_eq!(out_img.get_pixel(x, y), base.get_pixel(x, y));
            }
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn separates_landscape_and_portrait_and_skips_output_dir_on_rescan() {
        let dir = temp_dir("orient");
        let land_path = dir.join("land.jpg");
        let port_path = dir.join("port.png");
        let wm_land = dir.join("wm_land.png");
        let wm_port = dir.join("wm_port.png");

        image::RgbImage::from_pixel(300, 200, image::Rgb([20, 40, 80]))
            .save(&land_path)
            .unwrap();
        RgbaImage::from_pixel(200, 300, Rgba([80, 40, 20, 255]))
            .save(&port_path)
            .unwrap();
        RgbaImage::from_pixel(100, 20, Rgba([0, 255, 0, 255]))
            .save(&wm_land)
            .unwrap();
        RgbaImage::from_pixel(50, 50, Rgba([255, 0, 255, 128]))
            .save(&wm_port)
            .unwrap();

        let scanned = scan_paths(std::slice::from_ref(&dir));
        assert_eq!(scanned.len(), 4); // 2 photos + 2 wms in same test dir

        let req = BatchRequest {
            output_mode: OutputMode::Lossless,
            compress_quality: None,
            replace_original: false,
            categorize_by_orientation: false,
            images: vec![
                land_path.to_string_lossy().to_string(),
                port_path.to_string_lossy().to_string(),
            ],
            landscape: Some(OrientationConfig {
                watermark_path: wm_land.to_string_lossy().to_string(),
                placement: Placement::Bottom,
                opacity: 1.0,
                size_percent: 100.0,
            }),
            portrait: Some(OrientationConfig {
                watermark_path: wm_port.to_string_lossy().to_string(),
                placement: Placement::Center,
                opacity: 0.5,
                size_percent: 50.0,
            }),
        };

        let (jobs, skipped, _) = plan_batch_jobs(&req).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(jobs.len(), 2);

        let prep_l = PreparedWatermark::from_config(req.landscape.as_ref().unwrap()).unwrap();
        let prep_p = PreparedWatermark::from_config(req.portrait.as_ref().unwrap()).unwrap();
        for job in &jobs {
            match job.orientation {
                Orientation::Landscape => {
                    process_single_job(job, &prep_l, req.output_mode, 82, None).unwrap();
                }
                Orientation::Portrait => {
                    process_single_job(job, &prep_p, req.output_mode, 82, None).unwrap();
                }
            }
        }

        // Verify .jpg in Lossless mode saved as .png inside ATwatermark folder
        assert!(dir.join("ATwatermark").join("land.png").exists());
        assert!(dir.join("ATwatermark").join("port.png").exists());

        // Re-scanning parent folder must ignore ATwatermark subfolder!
        let rescan = scan_paths(std::slice::from_ref(&dir));
        assert_eq!(rescan.len(), 4);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exif_orientation_reset_patches_tag() {
        // Minimal little-endian TIFF header + 1 IFD0 entry (Orientation = 6)
        let mut exif = vec![
            b'E', b'x', b'i', b'f', 0, 0,
            b'I', b'I', 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00,
            0x01, 0x00, // 1 entry
            0x12, 0x01, // tag 0x0112 (Orientation)
            0x03, 0x00, // type SHORT
            0x01, 0x00, 0x00, 0x00, // count 1
            0x06, 0x00, 0x00, 0x00, // value 6
        ];
        reset_exif_orientation_to_one(&mut exif);
        assert_eq!(exif[24], 1);
        assert_eq!(exif[25], 0);
    }

    #[test]
    fn original_q100_keeps_jpg_and_webp_lossless_preserves_pixels() {
        let dir = temp_dir("modes");
        let jpg_path = dir.join("shot.jpg");
        let png_path = dir.join("art.png");
        let svg_wm = dir.join("logo.svg");

        image::RgbImage::from_pixel(400, 200, image::Rgb([30, 60, 90]))
            .save(&jpg_path)
            .unwrap();
        let mut art = RgbaImage::new(200, 300);
        for (x, y, px) in art.enumerate_pixels_mut() {
            *px = Rgba([(x % 256) as u8, (y % 256) as u8, 120, 255]);
        }
        art.save(&png_path).unwrap();

        fs::write(
            &svg_wm,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="40"><rect width="50" height="40" fill="white"/></svg>"#,
        )
        .unwrap();

        // Test OriginalQ100 outputs .jpg for .jpg input
        let req_q100 = BatchRequest {
            output_mode: OutputMode::OriginalQ100,
            compress_quality: None,
            replace_original: false,
            categorize_by_orientation: false,
            images: vec![jpg_path.to_string_lossy().to_string()],
            landscape: Some(OrientationConfig {
                watermark_path: svg_wm.to_string_lossy().to_string(),
                placement: Placement::TopLeft,
                opacity: 1.0,
                size_percent: 100.0,
            }),
            portrait: None,
        };
        let (jobs_q, _, _) = plan_batch_jobs(&req_q100).unwrap();
        assert_eq!(jobs_q.len(), 1);
        assert_eq!(ext_lower(&jobs_q[0].output_path), "jpg");
        let prep_l = PreparedWatermark::from_config(req_q100.landscape.as_ref().unwrap()).unwrap();
        process_single_job(&jobs_q[0], &prep_l, req_q100.output_mode, 82, None).unwrap();
        assert!(jobs_q[0].output_path.exists());

        // Test WebpLossless keeps pixels untouched outside watermark
        let req_webp = BatchRequest {
            output_mode: OutputMode::WebpLossless,
            compress_quality: None,
            replace_original: false,
            categorize_by_orientation: false,
            images: vec![png_path.to_string_lossy().to_string()],
            landscape: None,
            portrait: Some(OrientationConfig {
                watermark_path: svg_wm.to_string_lossy().to_string(),
                placement: Placement::Top,
                opacity: 0.5,
                size_percent: 100.0,
            }),
        };
        let (jobs_w, _, _) = plan_batch_jobs(&req_webp).unwrap();
        assert_eq!(jobs_w.len(), 1);
        assert_eq!(ext_lower(&jobs_w[0].output_path), "webp");
        let prep_p = PreparedWatermark::from_config(req_webp.portrait.as_ref().unwrap()).unwrap();
        process_single_job(&jobs_w[0], &prep_p, req_webp.output_mode, 82, None).unwrap();

        let out_webp = image::open(&jobs_w[0].output_path).unwrap().to_rgba8();
        assert_eq!(out_webp.dimensions(), (200, 300));
        for y in 90..300 {
            for x in 0..200 {
                assert_eq!(out_webp.get_pixel(x, y), art.get_pixel(x, y));
            }
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compress_mode_and_orientation_fallback() {
        let dir = temp_dir("compress_fallback");
        let opaque_png = dir.join("opaque_shot.png");
        let trans_png = dir.join("trans_graphic.png");
        let wm_path = dir.join("wm.png");

        // Opaque portrait PNG (no real alpha < 255)
        let mut opaque = RgbaImage::new(400, 600);
        for (x, y, px) in opaque.enumerate_pixels_mut() {
            *px = Rgba([((x * 3) % 256) as u8, ((y * 5) % 256) as u8, 180, 255]);
        }
        opaque.save(&opaque_png).unwrap();

        // Transparent landscape PNG (has alpha < 255)
        let mut trans = RgbaImage::new(600, 400);
        for (x, y, px) in trans.enumerate_pixels_mut() {
            let a = if y < 200 { 128 } else { 255 };
            *px = Rgba([(x % 256) as u8, 120, 200, a]);
        }
        trans.save(&trans_png).unwrap();

        RgbaImage::from_pixel(100, 20, Rgba([255, 255, 255, 255]))
            .save(&wm_path)
            .unwrap();

        // Only landscape watermark provided -> portrait opaque_shot.png must fall back to landscape!
        let req = BatchRequest {
            output_mode: OutputMode::Compress,
            compress_quality: Some(75),
            replace_original: false,
            categorize_by_orientation: false,
            images: vec![
                opaque_png.to_string_lossy().to_string(),
                trans_png.to_string_lossy().to_string(),
            ],
            landscape: Some(OrientationConfig {
                watermark_path: wm_path.to_string_lossy().to_string(),
                placement: Placement::Bottom,
                opacity: 1.0,
                size_percent: 100.0,
            }),
            portrait: None,
        };

        let (jobs, skipped, _) = plan_batch_jobs(&req).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(jobs.len(), 2);

        let prep_l = PreparedWatermark::from_config(req.landscape.as_ref().unwrap()).unwrap();
        let alloc = OutputPathAllocator::default();

        let out1 = process_single_job(&jobs[0], &prep_l, req.output_mode, 75, Some(&alloc)).unwrap();
        let out2 = process_single_job(&jobs[1], &prep_l, req.output_mode, 75, Some(&alloc)).unwrap();

        assert_eq!(ext_lower(&out1), "jpg");
        assert_eq!(ext_lower(&out2), "png");
        assert!(out1.exists());
        assert!(out2.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_original_overwrites_in_place_and_skips_atwatermark_folder() {
        let dir = temp_dir("replace_orig");
        let jpg_path = dir.join("photo.jpg");
        let png_path = dir.join("graphic.png");
        let wm_path = dir.join("wm.png");

        image::RgbImage::from_pixel(200, 100, image::Rgb([10, 20, 30]))
            .save(&jpg_path)
            .unwrap();
        RgbaImage::from_pixel(200, 100, Rgba([10, 20, 30, 255]))
            .save(&png_path)
            .unwrap();
        RgbaImage::from_pixel(100, 20, Rgba([255, 255, 255, 255]))
            .save(&wm_path)
            .unwrap();

        // In OriginalQ100 + replace_original=true, both files are overwritten in-place without ATwatermark/
        let req_q100 = BatchRequest {
            output_mode: OutputMode::OriginalQ100,
            compress_quality: None,
            replace_original: true,
            categorize_by_orientation: true,
            images: vec![
                jpg_path.to_string_lossy().to_string(),
                png_path.to_string_lossy().to_string(),
            ],
            landscape: Some(OrientationConfig {
                watermark_path: wm_path.to_string_lossy().to_string(),
                placement: Placement::Top,
                opacity: 1.0,
                size_percent: 100.0,
            }),
            portrait: None,
        };

        let (jobs, skipped, out_dirs) = plan_batch_jobs(&req_q100).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(jobs.len(), 2);
        assert!(!dir.join("ATwatermark").exists());
        assert_eq!(out_dirs, vec![dir.to_string_lossy().to_string()]);

        let prep = PreparedWatermark::from_config(req_q100.landscape.as_ref().unwrap()).unwrap();
        let out_jpg = process_single_job(&jobs[0], &prep, req_q100.output_mode, 82, None).unwrap();
        let out_png = process_single_job(&jobs[1], &prep, req_q100.output_mode, 82, None).unwrap();

        assert_eq!(out_jpg, jpg_path);
        assert_eq!(out_png, png_path);
        assert!(!dir.join("ATwatermark").exists());

        let updated_png = image::open(&png_path).unwrap().to_rgba8();
        assert_eq!(updated_png.get_pixel(10, 10), &Rgba([255, 255, 255, 255]));

        // In Lossless + replace_original=true, photo.jpg converts to photo.png and removes photo.jpg
        let req_lossless = BatchRequest {
            output_mode: OutputMode::Lossless,
            compress_quality: None,
            replace_original: true,
            categorize_by_orientation: true,
            images: vec![jpg_path.to_string_lossy().to_string()],
            landscape: req_q100.landscape.clone(),
            portrait: None,
        };
        let (jobs2, _, _) = plan_batch_jobs(&req_lossless).unwrap();
        let converted = process_single_job(&jobs2[0], &prep, OutputMode::Lossless, 82, None).unwrap();
        assert_eq!(converted, dir.join("photo.png"));
        assert!(converted.exists());
        assert!(!jpg_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn categorize_by_orientation_creates_landscape_and_portrait_subfolders() {
        let dir = temp_dir("categorize");
        let land_path = dir.join("wide.png");
        let port_path = dir.join("tall.png");
        let wm_path = dir.join("wm.png");

        RgbaImage::from_pixel(400, 200, Rgba([20, 40, 80, 255]))
            .save(&land_path)
            .unwrap();
        RgbaImage::from_pixel(200, 400, Rgba([80, 40, 20, 255]))
            .save(&port_path)
            .unwrap();
        RgbaImage::from_pixel(100, 20, Rgba([255, 255, 255, 255]))
            .save(&wm_path)
            .unwrap();

        let req = BatchRequest {
            output_mode: OutputMode::Compress,
            compress_quality: Some(70),
            replace_original: false,
            categorize_by_orientation: true,
            images: vec![
                land_path.to_string_lossy().to_string(),
                port_path.to_string_lossy().to_string(),
            ],
            landscape: Some(OrientationConfig {
                watermark_path: wm_path.to_string_lossy().to_string(),
                placement: Placement::Center,
                opacity: 1.0,
                size_percent: 100.0,
            }),
            portrait: None,
        };

        let (jobs, skipped, out_dirs) = plan_batch_jobs(&req).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(jobs.len(), 2);
        // out_dirs points to the top-level ATwatermark folder
        assert_eq!(out_dirs, vec![dir.join("ATwatermark").to_string_lossy().to_string()]);

        let prep = PreparedWatermark::from_config(req.landscape.as_ref().unwrap()).unwrap();
        let alloc = OutputPathAllocator::default();
        for job in &jobs {
            process_single_job(job, &prep, req.output_mode, 70, Some(&alloc)).unwrap();
        }

        assert!(dir.join("ATwatermark").join("Landscape").join("wide.jpg").exists());
        assert!(dir.join("ATwatermark").join("Portrait").join("tall.jpg").exists());

        // Rescanning parent folder must skip ATwatermark and all its subfolders
        let rescan = scan_paths(std::slice::from_ref(&dir));
        assert_eq!(rescan.len(), 3); // wide.png, tall.png, wm.png only

        let _ = fs::remove_dir_all(&dir);
    }
}
