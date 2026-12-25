const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const PLACEMENT_NAMES = {
  center: "Center",
  top: "Top",
  bottom: "Bottom",
  top_left: "Top Left",
  top_right: "Top Right",
  bottom_left: "Bottom Left",
  bottom_right: "Bottom Right",
};

const state = {
  outputMode: "compress", // Default: "compress" | "original_q100" | "lossless" | "webp_lossless"
  compressQuality: 70, // default 70%
  categorizeByOrientation: true, // checked by default
  replaceOriginal: false, // unchecked by default
  files: [], // [{ path, name, width, height, orientation: "landscape" | "portrait" }]
  processing: false,
  updating: false,
  queueDrawerOpen: false,
  availableUpdate: null,

  landscape: {
    wmPath: null,
    wmName: null,
    wmWidth: 0,
    wmHeight: 0,
    wmImg: null,
    placement: "center",
    opacity: 100, // default 100%
    size: 100, // default Fit Image Width (100%)
    previewIndex: 0,
    previewPath: null,
    previewImg: null,
    previewOrigW: 1920,
    previewOrigH: 1080,
  },

  portrait: {
    wmPath: null,
    wmName: null,
    wmWidth: 0,
    wmHeight: 0,
    wmImg: null,
    placement: "center",
    opacity: 100, // default 100%
    size: 100, // default Fit Image Width (100%)
    previewIndex: 0,
    previewPath: null,
    previewImg: null,
    previewOrigW: 1080,
    previewOrigH: 1440,
  },
};

const el = {
  appShell: document.querySelector(".app-shell"),
  githubBtn: document.getElementById("githubBtn"),
  compressQualityPill: document.getElementById("compressQualityPill"),
  compressQuality: document.getElementById("compressQuality"),
  compressQualityVal: document.getElementById("compressQualityVal"),
  imagesDropzone: document.getElementById("imagesDropzone"),
  addFilesBtn: document.getElementById("addFilesBtn"),
  addFolderBtn: document.getElementById("addFolderBtn"),
  clearFilesBtn: document.getElementById("clearFilesBtn"),
  queuePills: document.getElementById("queuePills"),
  totalCountLabel: document.getElementById("totalCountLabel"),
  landCountLabel: document.getElementById("landCountLabel"),
  portCountLabel: document.getElementById("portCountLabel"),
  toggleQueueBtn: document.getElementById("toggleQueueBtn"),
  queueDrawer: document.getElementById("queueDrawer"),
  queueDrawerTitle: document.getElementById("queueDrawerTitle"),
  closeQueueDrawerBtn: document.getElementById("closeQueueDrawerBtn"),
  queueList: document.getElementById("queueList"),

  landChip: document.getElementById("landChip"),
  portChip: document.getElementById("portChip"),
  copyLandToPortBtn: document.getElementById("copyLandToPortBtn"),
  copyPortToLandBtn: document.getElementById("copyPortToLandBtn"),

  landscapeCanvas: document.getElementById("landscapeCanvas"),
  portraitCanvas: document.getElementById("portraitCanvas"),
  landRemoveImgBtn: document.getElementById("landRemoveImgBtn"),
  portRemoveImgBtn: document.getElementById("portRemoveImgBtn"),
  landscapePreviewMeta: document.getElementById("landscapePreviewMeta"),
  portraitPreviewMeta: document.getElementById("portraitPreviewMeta"),
  landscapePager: document.getElementById("landscapePager"),
  portraitPager: document.getElementById("portraitPager"),
  landPrevImgBtn: document.getElementById("landPrevImgBtn"),
  landNextImgBtn: document.getElementById("landNextImgBtn"),
  landPagerLabel: document.getElementById("landPagerLabel"),
  portPrevImgBtn: document.getElementById("portPrevImgBtn"),
  portNextImgBtn: document.getElementById("portNextImgBtn"),
  portPagerLabel: document.getElementById("portPagerLabel"),

  landscapeWmDropzone: document.getElementById("landscapeWmDropzone"),
  portraitWmDropzone: document.getElementById("portraitWmDropzone"),
  landscapeWmThumb: document.getElementById("landscapeWmThumb"),
  portraitWmThumb: document.getElementById("portraitWmThumb"),
  landscapeWmName: document.getElementById("landscapeWmName"),
  portraitWmName: document.getElementById("portraitWmName"),
  landscapeWmMeta: document.getElementById("landscapeWmMeta"),
  portraitWmMeta: document.getElementById("portraitWmMeta"),
  selectLandscapeWmBtn: document.getElementById("selectLandscapeWmBtn"),
  selectPortraitWmBtn: document.getElementById("selectPortraitWmBtn"),
  clearLandscapeWmBtn: document.getElementById("clearLandscapeWmBtn"),
  clearPortraitWmBtn: document.getElementById("clearPortraitWmBtn"),

  landscapePlacementLabel: document.getElementById("landscapePlacementLabel"),
  portraitPlacementLabel: document.getElementById("portraitPlacementLabel"),

  landOpacity: document.getElementById("landOpacity"),
  portOpacity: document.getElementById("portOpacity"),
  landOpacityVal: document.getElementById("landOpacityVal"),
  portOpacityVal: document.getElementById("portOpacityVal"),

  landSize: document.getElementById("landSize"),
  portSize: document.getElementById("portSize"),
  landSizeVal: document.getElementById("landSizeVal"),
  portSizeVal: document.getElementById("portSizeVal"),
  landFitBtn: document.getElementById("landFitBtn"),
  portFitBtn: document.getElementById("portFitBtn"),

  footerStatus: document.getElementById("footerStatus"),
  footerStatusText: document.getElementById("footerStatusText"),
  categorizeChk: document.getElementById("categorizeChk"),
  categorizeToggleLabel: document.getElementById("categorizeToggleLabel"),
  replaceOriginalChk: document.getElementById("replaceOriginalChk"),
  replaceToggleLabel: document.getElementById("replaceToggleLabel"),
  processBtn: document.getElementById("processBtn"),
  processBtnLabel: document.getElementById("processBtnLabel"),
  processingOverlay: document.getElementById("processingOverlay"),
  processingTitle: document.getElementById("processingTitle"),
  processingCount: document.getElementById("processingCount"),
  overlayProgressFill: document.getElementById("overlayProgressFill"),
  processingFile: document.getElementById("processingFile"),
  abortBtn: document.getElementById("abortBtn"),
  abortBtnLabel: document.getElementById("abortBtnLabel"),
  updateModal: document.getElementById("updateModal"),
  updateVersionText: document.getElementById("updateVersionText"),
  updateNotes: document.getElementById("updateNotes"),
  updateProgressWrap: document.getElementById("updateProgressWrap"),
  updateProgressFill: document.getElementById("updateProgressFill"),
  updateProgressText: document.getElementById("updateProgressText"),
  updateActions: document.getElementById("updateActions"),
  updateLaterBtn: document.getElementById("updateLaterBtn"),
  updateNowBtn: document.getElementById("updateNowBtn"),
  toastContainer: document.getElementById("toastContainer"),
};

function loadImageElement(src) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = (err) => reject(err);
    img.src = src;
  });
}

function getOrientationFiles(orientation) {
  return state.files.filter((f) => f.orientation === orientation);
}

function getEffectiveWatermark(orientation) {
  const primary = state[orientation];
  if (primary.wmPath && primary.wmImg) {
    return { cfg: primary, isFallback: false, sourceOrientation: orientation };
  }
  const otherOrientation = orientation === "landscape" ? "portrait" : "landscape";
  const fallback = state[otherOrientation];
  if (fallback.wmPath && fallback.wmImg) {
    return { cfg: fallback, isFallback: true, sourceOrientation: otherOrientation };
  }
  return null;
}

function computePlacementCoords(imgW, imgH, wmW, wmH, placement) {
  switch (placement) {
    case "center":
      return { x: Math.round((imgW - wmW) / 2), y: Math.round((imgH - wmH) / 2) };
    case "top":
      return { x: Math.round((imgW - wmW) / 2), y: 0 };
    case "bottom":
      return { x: Math.round((imgW - wmW) / 2), y: imgH - wmH };
    case "top_left":
      return { x: 0, y: 0 };
    case "top_right":
      return { x: imgW - wmW, y: 0 };
    case "bottom_left":
      return { x: 0, y: imgH - wmH };
    case "bottom_right":
      return { x: imgW - wmW, y: imgH - wmH };
    default:
      return { x: Math.round((imgW - wmW) / 2), y: Math.round((imgH - wmH) / 2) };
  }
}

function drawSampleBackdrop(ctx, w, h, orientation) {
  const grad = ctx.createLinearGradient(0, 0, w, h);
  if (orientation === "landscape") {
    grad.addColorStop(0, "#1c2436");
    grad.addColorStop(0.55, "#192b3a");
    grad.addColorStop(1, "#14262b");
  } else {
    grad.addColorStop(0, "#231d36");
    grad.addColorStop(0.55, "#1b2438");
    grad.addColorStop(1, "#14242b");
  }
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, w, h);

  ctx.strokeStyle = "rgba(255, 255, 255, 0.06)";
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(w / 3, 0);
  ctx.lineTo(w / 3, h);
  ctx.moveTo((w * 2) / 3, 0);
  ctx.lineTo((w * 2) / 3, h);
  ctx.moveTo(0, h / 3);
  ctx.lineTo(w, h / 3);
  ctx.moveTo(0, (h * 2) / 3);
  ctx.lineTo(w, (h * 2) / 3);
  ctx.stroke();

  ctx.fillStyle = "rgba(255, 255, 255, 0.22)";
  ctx.font = "600 13px 'Segoe UI', system-ui, sans-serif";
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  const label = orientation === "landscape" ? "Landscape Sample" : "Portrait Sample";
  ctx.fillText(label, w / 2, h / 2);
}

function renderPreview(orientation) {
  const previewState = state[orientation];
  const effective = getEffectiveWatermark(orientation);
  const canvas = orientation === "landscape" ? el.landscapeCanvas : el.portraitCanvas;
  const stage = canvas.parentElement;
  const maxStageW = Math.max(220, stage.clientWidth - 24);
  const maxStageH = Math.max(150, stage.clientHeight - 24);

  const origW = previewState.previewImg
    ? previewState.previewOrigW
    : orientation === "landscape"
    ? 1920
    : 1080;
  const origH = previewState.previewImg
    ? previewState.previewOrigH
    : orientation === "landscape"
    ? 1080
    : 1440;

  const scale = Math.min(maxStageW / origW, maxStageH / origH);
  const cssW = Math.max(40, Math.round(origW * scale));
  const cssH = Math.max(40, Math.round(origH * scale));
  const dpr = window.devicePixelRatio || 1;

  canvas.style.width = `${cssW}px`;
  canvas.style.height = `${cssH}px`;
  canvas.width = Math.round(cssW * dpr);
  canvas.height = Math.round(cssH * dpr);

  const ctx = canvas.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, cssW, cssH);

  if (previewState.previewImg) {
    ctx.drawImage(previewState.previewImg, 0, 0, cssW, cssH);
  } else {
    drawSampleBackdrop(ctx, cssW, cssH, orientation);
  }

  if (effective && effective.cfg.wmImg && effective.cfg.wmWidth > 0 && effective.cfg.wmHeight > 0) {
    const wmCfg = effective.cfg;
    const targetWmOrigW = Math.max(1, Math.round(origW * (wmCfg.size / 100)));
    const targetWmOrigH = Math.max(
      1,
      Math.round(targetWmOrigW * (wmCfg.wmHeight / wmCfg.wmWidth))
    );
    const { x: origX, y: origY } = computePlacementCoords(
      origW,
      origH,
      targetWmOrigW,
      targetWmOrigH,
      wmCfg.placement
    );

    const drawX = origX * (cssW / origW);
    const drawY = origY * (cssH / origH);
    const drawW = targetWmOrigW * (cssW / origW);
    const drawH = targetWmOrigH * (cssH / origH);

    ctx.save();
    ctx.globalAlpha = wmCfg.opacity / 100;
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(wmCfg.wmImg, drawX, drawY, drawW, drawH);
    ctx.restore();
  }
}

function renderAllPreviews() {
  renderPreview("landscape");
  renderPreview("portrait");
}

function updateAllWatermarkUIs() {
  updateWatermarkUI("landscape");
  updateWatermarkUI("portrait");
}

async function syncOrientationPreview(orientation) {
  const cfg = state[orientation];
  const list = getOrientationFiles(orientation);
  const metaEl = orientation === "landscape" ? el.landscapePreviewMeta : el.portraitPreviewMeta;
  const pagerEl = orientation === "landscape" ? el.landscapePager : el.portraitPager;
  const pagerLabel = orientation === "landscape" ? el.landPagerLabel : el.portPagerLabel;
  const removeBtn = orientation === "landscape" ? el.landRemoveImgBtn : el.portRemoveImgBtn;

  if (list.length === 0) {
    cfg.previewIndex = 0;
    cfg.previewPath = null;
    cfg.previewImg = null;
    cfg.previewOrigW = orientation === "landscape" ? 1920 : 1080;
    cfg.previewOrigH = orientation === "landscape" ? 1080 : 1440;
    metaEl.textContent =
      orientation === "landscape" ? "Sample 1920 \u00d7 1080" : "Sample 1080 \u00d7 1440";
    pagerEl.hidden = true;
    removeBtn.hidden = true;
    renderPreview(orientation);
    return;
  }

  removeBtn.hidden = false;
  if (cfg.previewIndex >= list.length) {
    cfg.previewIndex = list.length - 1;
  }

  const item = list[cfg.previewIndex];
  pagerEl.hidden = list.length <= 1;
  pagerLabel.textContent = `${cfg.previewIndex + 1} / ${list.length}`;
  metaEl.textContent = `${item.name} \u2022 ${item.width} \u00d7 ${item.height}`;

  if (cfg.previewPath !== item.path) {
    cfg.previewPath = item.path;
    try {
      const res = await invoke("load_preview_image", { path: item.path, maxEdge: 1280 });
      if (cfg.previewPath === item.path) {
        cfg.previewOrigW = res.orig_width;
        cfg.previewOrigH = res.orig_height;
        cfg.previewImg = await loadImageElement(res.data_url);
      }
    } catch (err) {
      showToast("Preview Error", String(err), null, true);
    }
  }

  renderPreview(orientation);
}

async function setWatermark(orientation, filePath) {
  try {
    const info = await invoke("load_watermark_info", { path: filePath });
    const img = await loadImageElement(info.data_url);

    const cfg = state[orientation];
    cfg.wmPath = info.path;
    cfg.wmName = info.name;
    cfg.wmWidth = info.width;
    cfg.wmHeight = info.height;
    cfg.wmImg = img;

    updateAllWatermarkUIs();
    renderAllPreviews();
    updateQueueUI();
  } catch (err) {
    showToast("Watermark Load Failed", String(err), null, true);
  }
}

function clearWatermark(orientation) {
  const cfg = state[orientation];
  cfg.wmPath = null;
  cfg.wmName = null;
  cfg.wmWidth = 0;
  cfg.wmHeight = 0;
  cfg.wmImg = null;
  updateAllWatermarkUIs();
  renderAllPreviews();
  updateQueueUI();
}

function updateWatermarkUI(orientation) {
  const cfg = state[orientation];
  const effective = getEffectiveWatermark(orientation);
  const dropzone = orientation === "landscape" ? el.landscapeWmDropzone : el.portraitWmDropzone;
  const thumb = orientation === "landscape" ? el.landscapeWmThumb : el.portraitWmThumb;
  const nameEl = orientation === "landscape" ? el.landscapeWmName : el.portraitWmName;
  const metaEl = orientation === "landscape" ? el.landscapeWmMeta : el.portraitWmMeta;
  const clearBtn = orientation === "landscape" ? el.clearLandscapeWmBtn : el.clearPortraitWmBtn;

  dropzone.classList.remove("has-wm", "is-fallback");

  if (cfg.wmPath && cfg.wmImg) {
    dropzone.classList.add("has-wm");
    thumb.innerHTML = "";
    const img = document.createElement("img");
    img.src = cfg.wmImg.src;
    img.alt = cfg.wmName;
    thumb.appendChild(img);
    nameEl.textContent = cfg.wmName;
    metaEl.textContent = `${cfg.wmWidth} \u00d7 ${cfg.wmHeight} px`;
    clearBtn.hidden = false;
  } else if (effective && effective.isFallback) {
    const srcName = effective.sourceOrientation === "landscape" ? "Landscape" : "Portrait";
    dropzone.classList.add("is-fallback");
    thumb.innerHTML = "";
    const img = document.createElement("img");
    img.src = effective.cfg.wmImg.src;
    img.alt = effective.cfg.wmName;
    thumb.appendChild(img);
    nameEl.textContent = `Using ${srcName}: ${effective.cfg.wmName}`;
    metaEl.textContent = `Using ${srcName} watermark & options \u2022 Drop or select to override`;
    clearBtn.hidden = true;
  } else {
    thumb.innerHTML = `
      <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
        <path d="M12 2.69l5.66 5.66a8 8 0 1 1-11.31 0z" />
      </svg>`;
    nameEl.textContent =
      orientation === "landscape"
        ? "Drop landscape watermark here"
        : "Drop portrait watermark here";
    metaEl.textContent = "PNG, SVG, WebP, JPG (transparent PNG recommended)";
    clearBtn.hidden = true;
  }
}

function updateControlsUI(orientation) {
  const cfg = state[orientation];
  const group = document.querySelector(`.placement-group[data-orientation="${orientation}"]`);
  group.querySelectorAll(".place-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.pos === cfg.placement);
  });

  const placementLabel =
    orientation === "landscape" ? el.landscapePlacementLabel : el.portraitPlacementLabel;
  placementLabel.textContent = PLACEMENT_NAMES[cfg.placement] || "Center";

  const opSlider = orientation === "landscape" ? el.landOpacity : el.portOpacity;
  const opVal = orientation === "landscape" ? el.landOpacityVal : el.portOpacityVal;
  opSlider.value = cfg.opacity;
  opVal.textContent = `${cfg.opacity}%`;

  const szSlider = orientation === "landscape" ? el.landSize : el.portSize;
  const szVal = orientation === "landscape" ? el.landSizeVal : el.portSizeVal;
  const fitBtn = orientation === "landscape" ? el.landFitBtn : el.portFitBtn;
  szSlider.value = cfg.size;
  if (cfg.size === 100) {
    szVal.textContent = "Fit Width (100%)";
    fitBtn.hidden = true;
  } else {
    szVal.textContent = `${cfg.size}% width`;
    fitBtn.hidden = false;
  }
}

function updateQueueUI() {
  const landFiles = getOrientationFiles("landscape");
  const portFiles = getOrientationFiles("portrait");
  const total = state.files.length;

  el.queuePills.hidden = total === 0;
  el.clearFilesBtn.hidden = total === 0;
  el.totalCountLabel.textContent = `${total} image${total === 1 ? "" : "s"}`;
  el.landCountLabel.textContent = `${landFiles.length} L`;
  el.portCountLabel.textContent = `${portFiles.length} P`;
  el.landChip.textContent = `${landFiles.length} image${landFiles.length === 1 ? "" : "s"}`;
  el.portChip.textContent = `${portFiles.length} image${portFiles.length === 1 ? "" : "s"}`;

  if (total === 0) {
    el.queueDrawer.hidden = true;
    state.queueDrawerOpen = false;
  } else if (state.queueDrawerOpen) {
    renderQueueDrawer();
  }

  const hasAnyWatermark = Boolean(state.landscape.wmPath || state.portrait.wmPath);
  const readyCount = hasAnyWatermark ? total : 0;

  el.processBtn.disabled = state.processing || readyCount === 0;

  if (state.processing) {
    el.processBtnLabel.textContent = "Processing...";
  } else if (readyCount > 0) {
    el.processBtnLabel.textContent = `Watermark ${readyCount} Image${readyCount === 1 ? "" : "s"}`;
  } else {
    el.processBtnLabel.textContent = "Apply Watermark";
  }

  el.footerStatus.classList.remove("warn");
  if (total > 0 && !hasAnyWatermark) {
    el.footerStatus.classList.add("warn");
    el.footerStatusText.textContent = "Select or drop at least one watermark (Landscape or Portrait)";
  } else if (state.replaceOriginal) {
    el.footerStatus.classList.add("warn");
    el.footerStatusText.innerHTML =
      "<strong>Replace mode active:</strong> original source files will be overwritten directly";
  } else if (portFiles.length > 0 && state.landscape.wmPath && !state.portrait.wmPath) {
    el.footerStatusText.innerHTML =
      "<strong>Portrait</strong> images will automatically use the <strong>Landscape</strong> watermark &amp; options";
  } else if (landFiles.length > 0 && state.portrait.wmPath && !state.landscape.wmPath) {
    el.footerStatusText.innerHTML =
      "<strong>Landscape</strong> images will automatically use the <strong>Portrait</strong> watermark &amp; options";
  } else if (state.categorizeByOrientation) {
    el.footerStatusText.innerHTML =
      "Saved in <strong>ATwatermark\\Landscape</strong> &amp; <strong>Portrait</strong> folders inside each source directory";
  } else {
    el.footerStatusText.innerHTML =
      "Results are saved automatically in an <strong>ATwatermark</strong> folder inside each source directory";
  }

  el.categorizeChk.disabled = state.replaceOriginal;
  el.categorizeToggleLabel.classList.toggle("is-disabled", state.replaceOriginal);
  el.categorizeToggleLabel.classList.toggle(
    "active",
    state.categorizeByOrientation && !state.replaceOriginal
  );
}

function renderQueueDrawer() {
  el.queueDrawerTitle.textContent = `Queued Images (${state.files.length})`;
  el.queueList.innerHTML = "";
  const frag = document.createDocumentFragment();
  state.files.forEach((f, idx) => {
    const chip = document.createElement("div");
    chip.className = "queue-item-chip";
    const tag = f.orientation === "landscape" ? "L" : "P";
    chip.innerHTML = `<span class="dot ${
      f.orientation === "landscape" ? "dot-land" : "dot-port"
    }"></span><span class="name" title="${escapeHtml(f.path)}">${escapeHtml(
      f.name
    )}</span><span>${tag}</span>`;
    const rmBtn = document.createElement("button");
    rmBtn.type = "button";
    rmBtn.title = "Remove from queue";
    rmBtn.innerHTML = "&times;";
    rmBtn.addEventListener("click", async () => {
      state.files.splice(idx, 1);
      updateQueueUI();
      await Promise.all([syncOrientationPreview("landscape"), syncOrientationPreview("portrait")]);
    });
    chip.appendChild(rmBtn);
    frag.appendChild(chip);
  });
  el.queueList.appendChild(frag);
}

function escapeHtml(str) {
  return str
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

async function addInputPaths(paths) {
  if (!paths || paths.length === 0) return;
  try {
    const scanned = await invoke("scan_image_paths", { paths });
    if (scanned.length === 0) {
      showToast(
        "No Supported Images Found",
        "No valid JPG, PNG, WebP, TIFF, BMP, or TGA images were found.",
        null,
        true
      );
      return;
    }

    const existing = new Set(state.files.map((f) => f.path.toLowerCase()));
    let added = 0;
    for (const item of scanned) {
      if (!existing.has(item.path.toLowerCase())) {
        state.files.push(item);
        existing.add(item.path.toLowerCase());
        added++;
      }
    }

    updateQueueUI();
    await Promise.all([syncOrientationPreview("landscape"), syncOrientationPreview("portrait")]);

    if (added > 0) {
      showToast("Images Added", `Added ${added} image${added === 1 ? "" : "s"} to queue.`);
    }
  } catch (err) {
    showToast("Scan Error", String(err), null, true);
  }
}

function copySettings(fromOrient, toOrient) {
  const src = state[fromOrient];
  const dst = state[toOrient];
  dst.placement = src.placement;
  dst.opacity = src.opacity;
  dst.size = src.size;
  if (src.wmPath && src.wmImg) {
    dst.wmPath = src.wmPath;
    dst.wmName = src.wmName;
    dst.wmWidth = src.wmWidth;
    dst.wmHeight = src.wmHeight;
    dst.wmImg = src.wmImg;
  }
  updateAllWatermarkUIs();
  updateControlsUI(toOrient);
  renderAllPreviews();
  updateQueueUI();
}

function showToast(title, message, folderPath = null, isError = false) {
  const toast = document.createElement("div");
  toast.className = `toast${isError ? " toast-error" : ""}`;

  const iconSvg = isError
    ? `<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="15" y1="9" x2="9" y2="15"/><line x1="9" y1="9" x2="15" y2="15"/></svg>`
    : `<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>`;

  toast.innerHTML = `
    <div class="toast-icon">${iconSvg}</div>
    <div class="toast-body">
      <div class="toast-title">${escapeHtml(title)}</div>
      <div class="toast-msg">${escapeHtml(message)}</div>
      ${
        folderPath
          ? `<div class="toast-actions"><button type="button" class="toast-btn">Open Output Folder</button></div>`
          : ""
      }
    </div>
    <button type="button" class="toast-close" aria-label="Dismiss">&times;</button>
  `;

  if (folderPath) {
    toast.querySelector(".toast-btn").addEventListener("click", () => {
      invoke("open_path", { path: folderPath }).catch(() => {});
    });
  }

  const remove = () => {
    if (toast.parentNode) toast.parentNode.removeChild(toast);
  };
  toast.querySelector(".toast-close").addEventListener("click", remove);
  el.toastContainer.appendChild(toast);

  const timeoutMs = folderPath ? 9000 : 4500;
  setTimeout(remove, timeoutMs);
}

function clearDropHighlights() {
  document.querySelectorAll(".drag-active").forEach((node) => node.classList.remove("drag-active"));
}

function resolveDropTarget(x, y) {
  const hit = document.elementFromPoint(x, y);
  const zone = hit ? hit.closest("[data-dropzone]") : null;
  return zone ? zone.dataset.dropzone : "images";
}

function setAppLocked(locked) {
  el.appShell.classList.toggle("is-processing", locked);
  el.appShell.inert = locked;
}

async function startProcessing() {
  if (state.processing || state.updating) return;
  if (!state.landscape.wmPath && !state.portrait.wmPath) return;
  if (state.files.length === 0) return;

  const payload = {
    output_mode: state.outputMode,
    compress_quality: state.compressQuality,
    replace_original: state.replaceOriginal,
    categorize_by_orientation: state.categorizeByOrientation,
    images: state.files.map((f) => f.path),
    landscape: state.landscape.wmPath
      ? {
          watermark_path: state.landscape.wmPath,
          placement: state.landscape.placement,
          opacity: state.landscape.opacity / 100,
          size_percent: state.landscape.size,
        }
      : null,
    portrait: state.portrait.wmPath
      ? {
          watermark_path: state.portrait.wmPath,
          placement: state.portrait.placement,
          opacity: state.portrait.opacity / 100,
          size_percent: state.portrait.size,
        }
      : null,
  };

  state.processing = true;
  clearDropHighlights();
  setAppLocked(true);
  el.processingTitle.textContent = "Watermarking Images...";
  el.processingCount.textContent = `0 / ${state.files.length} (0%)`;
  el.overlayProgressFill.style.width = "0%";
  el.processingFile.textContent = "Preparing batch...";
  el.abortBtn.disabled = false;
  el.abortBtnLabel.textContent = "Stop / Abort";
  el.processingOverlay.hidden = false;
  updateQueueUI();

  try {
    const result = await invoke("process_batch", { request: payload });
    const firstDir = result.output_dirs && result.output_dirs.length > 0 ? result.output_dirs[0] : null;
    const summaryParts = [`${result.processed} watermarked`];
    if (result.skipped > 0) summaryParts.push(`${result.skipped} skipped`);
    if (result.errors.length > 0) summaryParts.push(`${result.errors.length} failed`);

    const dirText = result.replaced
      ? "Original files replaced in place."
      : result.output_dirs.length === 1
      ? `Saved in ${result.output_dirs[0]}`
      : `Saved in ${result.output_dirs.length} ATwatermark folders`;

    if (result.replaced && result.output_files && result.output_files.length > 0) {
      const map = new Map(
        result.output_files.map((m) => [m.input_path.toLowerCase(), m.output_path])
      );
      state.files.forEach((f) => {
        const nextPath = map.get(f.path.toLowerCase());
        if (nextPath) {
          f.path = nextPath;
          const parts = nextPath.split(/[\\/]/);
          f.name = parts[parts.length - 1] || f.name;
        }
      });
      state.landscape.previewPath = null;
      state.portrait.previewPath = null;
      await Promise.all([syncOrientationPreview("landscape"), syncOrientationPreview("portrait")]);
    }

    const title = result.aborted ? "Watermarking Stopped" : "Watermarking Complete";
    showToast(
      title,
      `${summaryParts.join(" \u2022 ")}. ${dirText}`,
      firstDir,
      result.processed === 0 && result.errors.length > 0
    );
  } catch (err) {
    showToast("Processing Failed", String(err), null, true);
  } finally {
    state.processing = false;
    el.processingOverlay.hidden = true;
    setAppLocked(false);
    updateQueueUI();
  }
}

async function removeCurrentPreviewImage(orientation) {
  const cfg = state[orientation];
  const list = getOrientationFiles(orientation);
  if (list.length === 0) return;

  const target = list[cfg.previewIndex];
  if (!target) return;

  const idxInAll = state.files.findIndex((f) => f.path === target.path);
  if (idxInAll !== -1) {
    state.files.splice(idxInAll, 1);
  }

  if (cfg.previewIndex >= list.length - 1) {
    cfg.previewIndex = Math.max(0, list.length - 2);
  }
  cfg.previewPath = null;
  updateQueueUI();
  await syncOrientationPreview(orientation);
}

function formatBytes(bytes) {
  if (!bytes || bytes <= 0) return "0 B";
  const mb = bytes / (1024 * 1024);
  if (mb >= 1) return `${mb.toFixed(1)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

async function checkForAppUpdate() {
  try {
    const info = await invoke("check_for_update");
    if (!info) return;
    state.availableUpdate = info;
    el.updateVersionText.textContent = `v${info.current_version} \u2192 v${info.latest_version}`;
    if (info.release_notes) {
      el.updateNotes.textContent = info.release_notes;
      el.updateNotes.hidden = false;
    } else {
      el.updateNotes.hidden = true;
    }
    el.updateProgressWrap.hidden = true;
    el.updateActions.hidden = false;
    el.updateNowBtn.disabled = false;
    el.updateLaterBtn.disabled = false;
    setAppLocked(true);
    el.updateModal.hidden = false;
  } catch (_) {
    // Silent failure when offline or rate-limited
  }
}

function wireOrientationControls(orientation) {
  const group = document.querySelector(`.placement-group[data-orientation="${orientation}"]`);
  group.querySelectorAll(".place-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      state[orientation].placement = btn.dataset.pos;
      updateControlsUI(orientation);
      renderAllPreviews();
    });
  });

  const opSlider = orientation === "landscape" ? el.landOpacity : el.portOpacity;
  opSlider.addEventListener("input", () => {
    state[orientation].opacity = Number(opSlider.value);
    updateControlsUI(orientation);
    renderAllPreviews();
  });

  const szSlider = orientation === "landscape" ? el.landSize : el.portSize;
  szSlider.addEventListener("input", () => {
    state[orientation].size = Number(szSlider.value);
    updateControlsUI(orientation);
    renderAllPreviews();
  });

  const fitBtn = orientation === "landscape" ? el.landFitBtn : el.portFitBtn;
  fitBtn.addEventListener("click", () => {
    state[orientation].size = 100;
    updateControlsUI(orientation);
    renderAllPreviews();
  });

  const selectWmBtn = orientation === "landscape" ? el.selectLandscapeWmBtn : el.selectPortraitWmBtn;
  selectWmBtn.addEventListener("click", async () => {
    const path = await invoke("pick_watermark_file");
    if (path) await setWatermark(orientation, path);
  });

  const clearWmBtn = orientation === "landscape" ? el.clearLandscapeWmBtn : el.clearPortraitWmBtn;
  clearWmBtn.addEventListener("click", () => clearWatermark(orientation));

  const prevBtn = orientation === "landscape" ? el.landPrevImgBtn : el.portPrevImgBtn;
  const nextBtn = orientation === "landscape" ? el.landNextImgBtn : el.portNextImgBtn;
  const removeBtn = orientation === "landscape" ? el.landRemoveImgBtn : el.portRemoveImgBtn;

  removeBtn.addEventListener("click", () => {
    removeCurrentPreviewImage(orientation);
  });

  prevBtn.addEventListener("click", () => {
    const list = getOrientationFiles(orientation);
    if (list.length <= 1) return;
    state[orientation].previewIndex =
      (state[orientation].previewIndex - 1 + list.length) % list.length;
    syncOrientationPreview(orientation);
  });

  nextBtn.addEventListener("click", () => {
    const list = getOrientationFiles(orientation);
    if (list.length <= 1) return;
    state[orientation].previewIndex = (state[orientation].previewIndex + 1) % list.length;
    syncOrientationPreview(orientation);
  });
}

async function init() {
  // Prevent default browser navigation on accidental HTML5 drops
  document.addEventListener("dragover", (e) => e.preventDefault());
  document.addEventListener("drop", (e) => e.preventDefault());

  // Output format segmented buttons
  document.querySelectorAll("[data-output-mode]").forEach((btn) => {
    btn.addEventListener("click", () => {
      state.outputMode = btn.dataset.outputMode;
      document.querySelectorAll("[data-output-mode]").forEach((b) =>
        b.classList.toggle("active", b === btn)
      );
      el.compressQualityPill.hidden = state.outputMode !== "compress";
    });
  });

  el.compressQuality.addEventListener("input", () => {
    state.compressQuality = Number(el.compressQuality.value);
    el.compressQualityVal.textContent = `${state.compressQuality}%`;
  });

  el.categorizeChk.addEventListener("change", () => {
    state.categorizeByOrientation = el.categorizeChk.checked;
    updateQueueUI();
  });

  el.replaceOriginalChk.addEventListener("change", () => {
    state.replaceOriginal = el.replaceOriginalChk.checked;
    el.replaceToggleLabel.classList.toggle("active", state.replaceOriginal);
    updateQueueUI();
  });

  el.abortBtn.addEventListener("click", async () => {
    el.abortBtn.disabled = true;
    el.abortBtnLabel.textContent = "Stopping...";
    el.processingTitle.textContent = "Stopping...";
    try {
      await invoke("cancel_batch");
    } catch (_) {}
  });

  el.updateLaterBtn.addEventListener("click", () => {
    if (state.updating) return;
    el.updateModal.hidden = true;
    setAppLocked(false);
  });

  el.updateNowBtn.addEventListener("click", async () => {
    if (!state.availableUpdate || state.updating) return;
    state.updating = true;
    el.updateActions.hidden = true;
    el.updateProgressWrap.hidden = false;
    el.updateProgressFill.style.width = "0%";
    el.updateProgressText.textContent = "Starting download...";
    try {
      await invoke("download_and_install_update", {
        downloadUrl: state.availableUpdate.download_url,
      });
    } catch (err) {
      state.updating = false;
      el.updateActions.hidden = false;
      el.updateProgressWrap.hidden = true;
      showToast("Update Failed", String(err), null, true);
    }
  });

  // GitHub link
  el.githubBtn.addEventListener("click", () => {
    invoke("open_url", { url: "https://github.com/Qorege/ATwatermark.git" }).catch(() => {});
  });

  // Add Files / Folder / Clear
  el.addFilesBtn.addEventListener("click", async () => {
    const paths = await invoke("pick_image_files");
    if (paths && paths.length > 0) await addInputPaths(paths);
  });

  el.addFolderBtn.addEventListener("click", async () => {
    const paths = await invoke("pick_image_folders");
    if (paths && paths.length > 0) await addInputPaths(paths);
  });

  el.clearFilesBtn.addEventListener("click", async () => {
    state.files = [];
    updateQueueUI();
    await Promise.all([syncOrientationPreview("landscape"), syncOrientationPreview("portrait")]);
  });

  el.toggleQueueBtn.addEventListener("click", () => {
    state.queueDrawerOpen = !state.queueDrawerOpen;
    el.queueDrawer.hidden = !state.queueDrawerOpen;
    if (state.queueDrawerOpen) renderQueueDrawer();
  });

  el.closeQueueDrawerBtn.addEventListener("click", () => {
    state.queueDrawerOpen = false;
    el.queueDrawer.hidden = true;
  });

  el.copyLandToPortBtn.addEventListener("click", () => {
    copySettings("landscape", "portrait");
    showToast("Settings Copied", "Copied Landscape watermark & settings to Portrait.");
  });

  el.copyPortToLandBtn.addEventListener("click", () => {
    copySettings("portrait", "landscape");
    showToast("Settings Copied", "Copied Portrait watermark & settings to Landscape.");
  });

  wireOrientationControls("landscape");
  wireOrientationControls("portrait");

  el.processBtn.addEventListener("click", startProcessing);

  // Native Tauri Window Drag & Drop listeners
  await listen("native-drag-over", ({ payload }) => {
    if (state.processing || state.updating) return;
    clearDropHighlights();
    const zoneName = resolveDropTarget(payload.x, payload.y);
    const zoneEl = document.querySelector(`[data-dropzone="${zoneName}"]`);
    if (zoneEl) zoneEl.classList.add("drag-active");
  });

  await listen("native-drag-leave", () => {
    clearDropHighlights();
  });

  await listen("native-drag-drop", async ({ payload }) => {
    clearDropHighlights();
    if (state.processing || state.updating) return;
    const paths = payload.paths || [];
    if (paths.length === 0) return;

    const zoneName = resolveDropTarget(payload.x, payload.y);
    if (zoneName === "landscape-wm" && paths.length === 1) {
      await setWatermark("landscape", paths[0]);
    } else if (zoneName === "portrait-wm" && paths.length === 1) {
      await setWatermark("portrait", paths[0]);
    } else {
      await addInputPaths(paths);
    }
  });

  // Batch Progress Listener
  await listen("batch-progress", ({ payload }) => {
    const pct = payload.total > 0 ? Math.round((payload.done / payload.total) * 100) : 0;
    el.overlayProgressFill.style.width = `${pct}%`;
    el.processingCount.textContent = `${payload.done} / ${payload.total} (${pct}%)`;
    el.processingFile.textContent = payload.current_file || "";
  });

  // Update Download Progress Listener
  await listen("update-download-progress", ({ payload }) => {
    const total = payload.total || (state.availableUpdate ? state.availableUpdate.asset_size : 0);
    if (total > 0) {
      const pct = Math.min(100, Math.round((payload.downloaded / total) * 100));
      el.updateProgressFill.style.width = `${pct}%`;
      el.updateProgressText.textContent = `Downloading... ${formatBytes(payload.downloaded)} / ${formatBytes(total)} (${pct}%)`;
    } else {
      el.updateProgressText.textContent = `Downloading... ${formatBytes(payload.downloaded)}`;
    }
  });

  // Resize observer so previews stay crisp
  const ro = new ResizeObserver(() => {
    renderAllPreviews();
  });
  ro.observe(el.landscapeCanvas.parentElement);
  ro.observe(el.portraitCanvas.parentElement);

  updateControlsUI("landscape");
  updateControlsUI("portrait");
  updateAllWatermarkUIs();
  updateQueueUI();
  renderAllPreviews();

  // Non-blocking check for newer GitHub releases on startup
  checkForAppUpdate();
}

window.addEventListener("DOMContentLoaded", init);
