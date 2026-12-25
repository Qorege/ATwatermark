mod imaging;
mod updater;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use imaging::{
    load_preview_data_url, load_watermark_info as load_wm_info, plan_batch_jobs,
    process_single_job, scan_paths, BatchRequest, BatchResult, Orientation, OutputMode,
    OutputPathAllocator, PreparedWatermark, PreviewImageResult, ProcessedFileMap, ScannedImage,
    WatermarkInfo,
};
use rayon::prelude::*;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent};
use tauri_plugin_notification::NotificationExt;
use updater::UpdateInfo;

pub struct AppBatchState {
    pub cancel_flag: Arc<AtomicBool>,
}

#[derive(Clone, Serialize)]
struct DragPosPayload {
    x: f64,
    y: f64,
}

#[derive(Clone, Serialize)]
struct DragDropEventPayload {
    paths: Vec<String>,
    x: f64,
    y: f64,
}

#[derive(Clone, Serialize)]
struct BatchProgressPayload {
    done: usize,
    total: usize,
    current_file: String,
}

#[derive(Clone, Serialize)]
struct UpdateProgressPayload {
    downloaded: u64,
    total: u64,
}

#[tauri::command]
async fn scan_image_paths(paths: Vec<String>) -> Result<Vec<ScannedImage>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        scan_paths(&path_bufs)
    })
    .await
    .map_err(|e| format!("Scan task failed: {e}"))
}

#[tauri::command]
async fn load_preview_image(path: String, max_edge: u32) -> Result<PreviewImageResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        load_preview_data_url(&PathBuf::from(path), max_edge)
    })
    .await
    .map_err(|e| format!("Preview task failed: {e}"))?
}

#[tauri::command]
async fn load_watermark_info(path: String) -> Result<WatermarkInfo, String> {
    tauri::async_runtime::spawn_blocking(move || load_wm_info(&PathBuf::from(path)))
        .await
        .map_err(|e| format!("Watermark task failed: {e}"))?
}

#[tauri::command]
async fn pick_image_files(window: WebviewWindow) -> Vec<String> {
    rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("Select Images")
        .add_filter(
            "Images",
            &[
                "jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff", "tga", "gif", "qoi",
            ],
        )
        .pick_files()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|h| h.path().to_string_lossy().to_string())
        .collect()
}

#[tauri::command]
async fn pick_image_folders(window: WebviewWindow) -> Vec<String> {
    rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("Select Folders")
        .pick_folders()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|h| h.path().to_string_lossy().to_string())
        .collect()
}

#[tauri::command]
async fn pick_watermark_file(window: WebviewWindow) -> Option<String> {
    rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("Select Watermark Image")
        .add_filter(
            "Watermark Images",
            &["png", "svg", "svgz", "webp", "jpg", "jpeg", "bmp", "tif", "tiff"],
        )
        .pick_file()
        .await
        .map(|h| h.path().to_string_lossy().to_string())
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    opener::open_browser(&url).map_err(|e| format!("Could not open URL: {e}"))
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    opener::open(&path).map_err(|e| format!("Could not open folder: {e}"))
}

#[tauri::command]
fn cancel_batch(state: State<'_, AppBatchState>) {
    state.cancel_flag.store(true, Ordering::SeqCst);
}

#[tauri::command]
async fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    tauri::async_runtime::spawn_blocking(updater::check_latest_release)
        .await
        .map_err(|e| format!("Update check task failed: {e}"))?
}

#[tauri::command]
async fn download_and_install_update(app: AppHandle, download_url: String) -> Result<(), String> {
    let app_for_progress = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last_emit = std::time::Instant::now();
        updater::download_and_replace_exe(&download_url, |downloaded, total| {
            let now = std::time::Instant::now();
            if now.duration_since(last_emit).as_millis() >= 60 || (total > 0 && downloaded >= total)
            {
                last_emit = now;
                let _ = app_for_progress.emit(
                    "update-download-progress",
                    UpdateProgressPayload { downloaded, total },
                );
            }
        })
    })
    .await
    .map_err(|e| format!("Update download task failed: {e}"))??;

    // Exit cleanly so the newly launched executable (or swap script) takes over
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn process_batch(
    app: AppHandle,
    state: State<'_, AppBatchState>,
    request: BatchRequest,
) -> Result<BatchResult, String> {
    state.cancel_flag.store(false, Ordering::SeqCst);
    let cancel_flag = Arc::clone(&state.cancel_flag);
    tauri::async_runtime::spawn_blocking(move || run_batch_blocking(&app, request, cancel_flag))
        .await
        .map_err(|e| format!("Batch task failed: {e}"))?
}

fn run_batch_blocking(
    app: &AppHandle,
    request: BatchRequest,
    cancel_flag: Arc<AtomicBool>,
) -> Result<BatchResult, String> {
    let prep_land = match request.landscape {
        Some(ref cfg) => Some(PreparedWatermark::from_config(cfg)?),
        None => None,
    };
    let prep_port = match request.portrait {
        Some(ref cfg) => Some(PreparedWatermark::from_config(cfg)?),
        None => None,
    };

    if prep_land.is_none() && prep_port.is_none() {
        return Err("Please select at least one watermark image.".to_string());
    }

    let (jobs, skipped, output_dirs) = plan_batch_jobs(&request)?;
    let total = jobs.len();
    let done_count = AtomicUsize::new(0);
    let processed_count = AtomicUsize::new(0);
    let errors = Mutex::new(Vec::<String>::new());
    let output_files = Mutex::new(Vec::<ProcessedFileMap>::with_capacity(total));
    let compress_quality = request.compress_quality.unwrap_or(70).clamp(10, 100);
    let compress_alloc = (request.output_mode == OutputMode::Compress).then(|| {
        if request.replace_original {
            OutputPathAllocator::with_reserved(&request.images)
        } else {
            OutputPathAllocator::default()
        }
    });

    jobs.par_iter().for_each(|job| {
        if cancel_flag.load(Ordering::Relaxed) {
            return;
        }

        // Fallback: if portrait watermark is missing, use landscape watermark/options & vice versa
        let prep = match job.orientation {
            Orientation::Landscape => prep_land.as_ref().or(prep_port.as_ref()),
            Orientation::Portrait => prep_port.as_ref().or(prep_land.as_ref()),
        };

        if let Some(wm) = prep {
            match process_single_job(
                job,
                wm,
                request.output_mode,
                compress_quality,
                compress_alloc.as_ref(),
            ) {
                Ok(out_path) => {
                    processed_count.fetch_add(1, Ordering::Relaxed);
                    if let Ok(mut guard) = output_files.lock() {
                        guard.push(ProcessedFileMap {
                            input_path: job.input_path.to_string_lossy().to_string(),
                            output_path: out_path.to_string_lossy().to_string(),
                        });
                    }
                }
                Err(err) => {
                    if let Ok(mut guard) = errors.lock() {
                        guard.push(format!("{}: {err}", job.input_path.display()));
                    }
                }
            }
        }

        let done = done_count.fetch_add(1, Ordering::Relaxed) + 1;
        let current_file = job
            .input_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let _ = app.emit(
            "batch-progress",
            BatchProgressPayload {
                done,
                total,
                current_file,
            },
        );
    });

    let aborted = cancel_flag.load(Ordering::Relaxed);
    let processed = processed_count.load(Ordering::Relaxed);
    let error_list = errors.into_inner().unwrap_or_default();
    let output_files = output_files.into_inner().unwrap_or_default();

    let (notif_title, notif_body) = if aborted {
        (
            "ATwatermark Stopped",
            format!("Stopped after watermarking {processed} of {total} images"),
        )
    } else if request.replace_original {
        (
            "ATwatermark Finished",
            format!("Watermarked and replaced {processed} original images"),
        )
    } else if output_dirs.len() == 1 {
        (
            "ATwatermark Finished",
            format!("Watermarked {processed} images into {}", output_dirs[0]),
        )
    } else {
        (
            "ATwatermark Finished",
            format!(
                "Watermarked {processed} images into {} ATwatermark folders",
                output_dirs.len()
            ),
        )
    };
    let _ = app
        .notification()
        .builder()
        .title(notif_title)
        .body(notif_body)
        .show();

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }

    Ok(BatchResult {
        processed,
        skipped,
        replaced: request.replace_original,
        aborted,
        errors: error_list,
        output_dirs,
        output_files,
    })
}

pub fn run() {
    updater::cleanup_old_update_artifacts();

    tauri::Builder::default()
        .manage(AppBatchState {
            cancel_flag: Arc::new(AtomicBool::new(false)),
        })
        .plugin(tauri_plugin_notification::init())
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(drag_event) = event {
                let scale = window.scale_factor().unwrap_or(1.0);
                match drag_event {
                    tauri::DragDropEvent::Enter { position, .. }
                    | tauri::DragDropEvent::Over { position } => {
                        let _ = window.emit(
                            "native-drag-over",
                            DragPosPayload {
                                x: position.x / scale,
                                y: position.y / scale,
                            },
                        );
                    }
                    tauri::DragDropEvent::Leave => {
                        let _ = window.emit("native-drag-leave", ());
                    }
                    tauri::DragDropEvent::Drop { paths, position } => {
                        let path_strings: Vec<String> = paths
                            .iter()
                            .map(|p| p.to_string_lossy().to_string())
                            .collect();
                        let _ = window.emit(
                            "native-drag-drop",
                            DragDropEventPayload {
                                paths: path_strings,
                                x: position.x / scale,
                                y: position.y / scale,
                            },
                        );
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            scan_image_paths,
            load_preview_image,
            load_watermark_info,
            pick_image_files,
            pick_image_folders,
            pick_watermark_file,
            open_url,
            open_path,
            cancel_batch,
            check_for_update,
            download_and_install_update,
            process_batch,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ATwatermark");
}
