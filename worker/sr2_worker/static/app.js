// YZ Sammie roto 2 — Interactive Roto Studio Frontend
// Pure ES Module, zero external dependencies, strict protocol.md conformance.

import { createI18n } from "./i18n.js";

const DEFAULT_OBJECT_COLORS = [
  "#ef4444", // 0 crimson
  "#22c55e", // 1 green
  "#3b82f6", // 2 blue
  "#f59e0b", // 3 amber
  "#a855f7", // 4 purple
  "#06b6d4", // 5 cyan
  "#ec4899", // 6 magenta
  "#84cc16", // 7 lime
];

const MODEL_META_FALLBACK = {
  Base: { display_name: "SAM 2.1 Base+", license_id: "apache-2.0", non_commercial: false },
  Large: { display_name: "SAM 2.1 Large", license_id: "apache-2.0", non_commercial: false },
  Efficient: { display_name: "EfficientTAM", license_id: "apache-2.0", non_commercial: false },
  Anime: { display_name: "SAM 2.1 Anime v1", license_id: "apache-2.0", non_commercial: false },
  matanyone: { display_name: "MatAnyone", license_id: "s-lab-1.0", non_commercial: true },
  matanyone2: { display_name: "MatAnyone 2", license_id: "s-lab-1.0", non_commercial: true },
  videomama: { display_name: "VideoMaMa UNet", license_id: "cc-by-nc-4.0", non_commercial: true },
  svd_vae: { display_name: "SVD XT VAE", license_id: "stability-community", non_commercial: true },
  minimax_transformer: { display_name: "MiniMax Transformer", license_id: "cc-by-nc-4.0", non_commercial: true },
  minimax_vae: { display_name: "MiniMax VAE", license_id: "cc-by-nc-4.0", non_commercial: true },
  propainter: { display_name: "ProPainter", license_id: "s-lab-1.0", non_commercial: true },
  flow_completion: { display_name: "Flow Completion", license_id: "s-lab-1.0", non_commercial: true },
  memfof: { display_name: "MEMFOF Optical Flow", license_id: "bsd-3-clause", non_commercial: false },
};

const ACTION_MODELS = {
  MatAnyone: ["matanyone"],
  MatAnyone2: ["matanyone2"],
  VideoMaMa: ["videomama", "svd_vae"],
  "MiniMax-Remover": ["minimax_transformer", "minimax_vae"],
  ProPainterX: ["propainter", "flow_completion", "memfof"],
};

const params = new URLSearchParams(window.location.search);
const initialLangParam = params.get("lang");
let savedLang = null;
try {
  savedLang = localStorage.getItem("yzsr2_lang");
} catch (_) {
  savedLang = null;
}
const detectedBrowserLang = (navigator.language || "").toLowerCase().startsWith("zh") ? "zh" : "en";
const i18n = createI18n(
  initialLangParam === "zh" || initialLangParam === "en"
    ? initialLangParam
    : savedLang === "zh" || savedLang === "en"
      ? savedLang
      : detectedBrowserLang
);
const { t } = i18n;

const state = {
  token: params.get("token") || "",
  sessionId: params.get("session") || params.get("session_id") || "",
  health: null,
  autoLoadedSessions: new Set(),
  session: null,
  hostContext: null,
  storageInfo: {
    storage_mode: "temp",
    storage_dir: "",
    frames_cache_dir: "",
    project_path: "",
    project_dir: "",
    default_export_dir: "",
  },
  exportDirAutoFilledFor: "",
  points: [],
  modelsCatalog: [],
  modelsDir: "",
  acceptedNcLicenses: {},

  currentFrame: 0,
  activeObjectId: 0,
  filterActiveObj: false,
  activeTab: "clip",
  viewMode: "seg_edit",
  showMasks: true,
  showOutlines: true,
  bgPreview: false,
  bgColorHex: "#00ff00",

  // Canvas & camera
  img: null,
  imgW: 0,
  imgH: 0,
  zoom: 1,
  panX: 0,
  panY: 0,
  hasFittedOnce: false,
  frameReqSeq: 0,
  hoverImgPos: null,
  hoverPoint: null,
  isPanning: false,
  panStartX: 0,
  panStartY: 0,
  panOriginX: 0,
  panOriginY: 0,
  spaceHeld: false,
  spaceDragged: false,
  scrubbing: false,

  // Playback
  playing: false,
  playTimer: null,
  playPending: false,

  // Job tracking
  activeJob: null,
  isStartingLoad: false,
  loadingClipPath: "",
  loadPreviewShown: false,
  loadPreviewInFlight: false,
  jobPollTimer: null,
  jobDismissTimer: null,
  jobWaiters: new Map(), // jobId -> { resolve, reject }
  clientSpeedEma: 0,
  lastByteSample: null,

  // Gate modals
  pendingNcResolve: null,
  pendingMissingResolve: null,

  // Misc timers
  heartbeatTimer: null,
  settingsDebounce: null,
  pendingSettings: {},
  toastSeq: 0,
};

// Cached DOM lookup
const $ = (id) => document.getElementById(id);

const els = {
  brandVer: $("brand-ver"),
  daemonPill: $("daemon-pill"),
  daemonPillText: $("daemon-pill-text"),
  sessionPill: $("session-pill"),
  sessionPillText: $("session-pill-text"),
  sessionPillRev: $("session-pill-rev"),
  btnApplyReturn: $("btn-apply-return"),
  btnModels: $("btn-models"),
  modelsCountBadge: $("models-count-badge"),
  btnLang: $("btn-lang"),
  btnRefresh: $("btn-refresh"),

  runtimeBanner: $("runtime-banner"),
  btnSetupRuntime: $("btn-setup-runtime"),
  btnRecheckRuntime: $("btn-recheck-runtime"),

  viewTabs: Array.from(document.querySelectorAll(".view-tab")),
  btnToggleMasks: $("btn-toggle-masks"),
  btnToggleOutlines: $("btn-toggle-outlines"),
  btnToggleBg: $("btn-toggle-bg"),
  inputBgColor: $("input-bgcolor"),
  btnZoomOut: $("btn-zoom-out"),
  btnZoomIn: $("btn-zoom-in"),
  btnZoomFit: $("btn-zoom-fit"),
  zoomReadout: $("zoom-readout"),

  canvasStage: $("canvas-stage"),
  canvas: $("viewport-canvas"),
  frameLoading: $("frame-loading"),
  frameLoadingText: $("frame-loading-text"),
  stageBgDecodePill: $("stage-bg-decode-pill"),
  stageBgDecodeText: $("stage-bg-decode-text"),
  stageBgDecodeFill: $("stage-bg-decode-fill"),
  btnBgDecodeCancel: $("btn-bg-decode-cancel"),
  stageLoadingOverlay: $("stage-loading-overlay"),
  loadingClipFile: $("loading-clip-file"),
  loadingProgressFill: $("loading-progress-fill"),
  loadingProgressMeta: $("loading-progress-meta"),
  btnLoadingCancel: $("btn-loading-cancel"),
  emptyStage: $("empty-stage"),
  emptyReasonText: $("empty-reason-text"),
  btnEmptyBrowse: $("btn-empty-browse"),
  hudCoords: $("hud-coords"),
  hudFrameInfo: $("hud-frame-info"),

  scrubberWrap: $("scrubber-wrap"),
  scrubberTrack: $("scrubber-track"),
  scrubberRange: $("scrubber-range"),
  scrubberMarkers: $("scrubber-markers"),
  scrubberPlayhead: $("scrubber-playhead"),
  btnPrevFrame: $("btn-prev-frame"),
  btnPlay: $("btn-play"),
  iconPlay: $("icon-play"),
  iconPause: $("icon-pause"),
  btnNextFrame: $("btn-next-frame"),
  inputFrame: $("input-frame"),
  frameTotal: $("frame-total"),
  tlFps: $("tl-fps"),
  btnSetIn: $("btn-set-in"),
  tlRangeLabel: $("tl-range-label"),
  btnSetOut: $("btn-set-out"),
  tlPointsBadge: $("tl-points-badge"),
  btnUndoPoint: $("btn-undo-point"),
  btnClearFrame: $("btn-clear-frame"),
  btnClearMenu: $("btn-clear-menu"),
  clearDropdown: $("clear-dropdown"),

  inspTabs: Array.from(document.querySelectorAll(".insp-tab")),
  inspPanes: Array.from(document.querySelectorAll(".insp-pane")),
  objectChips: $("object-chips"),
  btnFilterObj: $("btn-filter-obj"),
  btnRenameObj: $("btn-rename-obj"),

  // Clip
  clipMissingAlert: $("clip-missing-alert"),
  clipStatusTag: $("clip-status-tag"),
  metaLayer: $("meta-layer"),
  metaSession: $("meta-session"),
  metaPath: $("meta-path"),
  metaRes: $("meta-res"),
  metaFps: $("meta-fps"),
  metaFrames: $("meta-frames"),
  metaTrim: $("meta-trim"),
  metaStartFrame: $("meta-start-frame"),
  metaProjectRow: $("meta-project-row"),
  metaProject: $("meta-project"),
  clipStorageBadge: $("clip-storage-badge"),
  metaStorageDir: $("meta-storage-dir"),
  btnBrowseClip: $("btn-browse-clip"),
  inputSourcePath: $("input-source-path"),
  btnLoadClip: $("btn-load-clip"),
  chkUseTrim: $("chk-use-trim"),
  chkForceReload: $("chk-force-reload"),
  inputInPoint: $("input-in-point"),
  inputOutPoint: $("input-out-point"),
  btnApplyRange: $("btn-apply-range"),
  shortcutGrid: $("shortcut-grid"),

  // Track
  trackModelBadge: $("track-model-badge"),
  selectSamModel: $("select-sam-model"),
  btnPropagate: $("btn-propagate"),
  btnTrackBack: $("btn-track-back"),
  btnStepBack: $("btn-step-back"),
  btnStepFwd: $("btn-step-fwd"),
  btnTrackFwd: $("btn-track-fwd"),
  btnClearTracking: $("btn-clear-tracking"),
  rangeDedupeSens: $("range-dedupe-sens"),
  valDedupeSens: $("val-dedupe-sens"),
  btnDedupe: $("btn-dedupe"),
  btnDedupeUndo: $("btn-dedupe-undo"),
  rangeHoles: $("range-holes"),
  valHoles: $("val-holes"),
  rangeDots: $("range-dots"),
  valDots: $("val-dots"),
  rangeBorderFix: $("range-border-fix"),
  valBorderFix: $("val-border-fix"),
  rangeGrow: $("range-grow"),
  valGrow: $("val-grow"),
  chkAntialias: $("chk-antialias"),
  btnApplyCleanup: $("btn-apply-cleanup"),

  // Matte
  matteModelBadge: $("matte-model-badge"),
  selectMattingModel: $("select-matting-model"),
  selectMatanyRes: $("select-matany-res"),
  inputMatanyOverlap: $("input-matany-overlap"),
  rangeMatanyChunk: $("range-matany-chunk"),
  valMatanyChunk: $("val-matany-chunk"),
  chkMatanyCombined: $("chk-matany-combined"),
  btnRunMatting: $("btn-run-matting"),
  btnClearMatting: $("btn-clear-matting"),
  rangeMatanyGrow: $("range-matany-grow"),
  valMatanyGrow: $("val-matany-grow"),
  rangeMatanyGamma: $("range-matany-gamma"),
  valMatanyGamma: $("val-matany-gamma"),
  btnApplyMatteCleanup: $("btn-apply-matte-cleanup"),

  // Removal
  removalModelBadge: $("removal-model-badge"),
  selectRemovalMethod: $("select-removal-method"),
  rangeInpaintGrow: $("range-inpaint-grow"),
  valInpaintGrow: $("val-inpaint-grow"),
  minimaxParams: $("minimax-params"),
  rangeMinimaxSteps: $("range-minimax-steps"),
  valMinimaxSteps: $("val-minimax-steps"),
  selectMinimaxRes: $("select-minimax-res"),
  chkMinimaxTiling: $("chk-minimax-tiling"),
  propainterxParams: $("propainterx-params"),
  selectPropainterxRes: $("select-propainterx-res"),
  btnRunRemoval: $("btn-run-removal"),
  btnClearRemoval: $("btn-clear-removal"),

  // Export
  selectExportType: $("select-export-type"),
  selectExportFormat: $("select-export-format"),
  selectExportObject: $("select-export-object"),
  inputExportPrefix: $("input-export-prefix"),
  inputExportDir: $("input-export-dir"),
  btnBrowseExportDir: $("btn-browse-export-dir"),
  btnExport: $("btn-export"),
  exportLastResult: $("export-last-result"),

  // Job bar
  jobBar: $("job-bar"),
  jobStage: $("job-stage"),
  jobMsg: $("job-msg"),
  jobFrames: $("job-frames"),
  jobBytes: $("job-bytes"),
  jobSpeed: $("job-speed"),
  jobEta: $("job-eta"),
  jobPct: $("job-pct"),
  btnJobCancel: $("btn-job-cancel"),
  btnJobDismiss: $("btn-job-dismiss"),
  jobFill: $("job-fill"),

  // Overlays & modals
  sessionsPopover: $("sessions-popover"),
  toastContainer: $("toast-container"),

  modalModels: $("modal-models"),
  btnCloseModels: $("btn-close-models"),
  btnModelsFooterClose: $("btn-models-footer-close"),
  modelsDirPath: $("models-dir-path"),
  btnCopyModelsDir: $("btn-copy-models-dir"),
  modelsCatalogBody: $("models-catalog-body"),

  modalNc: $("modal-nc"),
  btnNcClose: $("btn-nc-close"),
  btnNcCancel: $("btn-nc-cancel"),
  btnNcAgree: $("btn-nc-agree"),
  ncModelsList: $("nc-models-list"),
  ncLicensesList: $("nc-licenses-list"),

  modalMissing: $("modal-missing"),
  btnMissingClose: $("btn-missing-close"),
  btnMissingCancel: $("btn-missing-cancel"),
  btnMissingDownload: $("btn-missing-download"),
  missingModelsList: $("missing-models-list"),
  missingTotalSize: $("missing-total-size"),
  missingModelsDir: $("missing-models-dir"),
};

const ctx = els.canvas.getContext("2d");

// ---------- Utilities ----------

function clearEl(el) {
  while (el.firstChild) el.removeChild(el.firstChild);
}

function el(tag, attrs = null, children = null) {
  const node = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === undefined || v === null) continue;
      if (k === "className") node.className = v;
      else if (k === "textContent") node.textContent = v;
      else if (k.startsWith("on") && typeof v === "function") node.addEventListener(k.slice(2), v);
      else node.setAttribute(k, String(v));
    }
  }
  if (children !== null) {
    const arr = Array.isArray(children) ? children : [children];
    for (const child of arr) {
      if (child === null || child === undefined) continue;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    }
  }
  return node;
}

function formatBytes(bytes) {
  const b = Number(bytes) || 0;
  if (b <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let val = b;
  while (val >= 1024 && i < units.length - 1) {
    val /= 1024;
    i++;
  }
  return `${val >= 100 || i === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[i]}`;
}

function formatEta(seconds) {
  if (!Number.isFinite(seconds) || seconds <= 0) return "";
  const s = Math.round(seconds);
  const m = Math.floor(s / 60);
  const r = s % 60;
  const h = Math.floor(m / 60);
  if (h > 0) return `${h}:${String(m % 60).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
  return `${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
}

function rgbToHex(rgb) {
  if (!Array.isArray(rgb) || rgb.length < 3) return "#00ff00";
  const c = (n) => Math.max(0, Math.min(255, Math.round(Number(n) || 0))).toString(16).padStart(2, "0");
  return `#${c(rgb[0])}${c(rgb[1])}${c(rgb[2])}`;
}

function hexToRgb(hex) {
  const clean = String(hex || "").replace("#", "");
  if (clean.length !== 6) return [0, 255, 0];
  return [
    parseInt(clean.slice(0, 2), 16) || 0,
    parseInt(clean.slice(2, 4), 16) || 0,
    parseInt(clean.slice(4, 6), 16) || 0,
  ];
}

function getObjectColor(objId) {
  const found = (state.session?.objects || []).find((o) => Number(o.id) === Number(objId));
  if (found && Array.isArray(found.color) && found.color.length >= 3) {
    return rgbToHex(found.color);
  }
  return DEFAULT_OBJECT_COLORS[Math.abs(objId) % DEFAULT_OBJECT_COLORS.length];
}

function getObjectName(objId) {
  const found = (state.session?.objects || []).find((o) => Number(o.id) === Number(objId));
  if (found && found.name) return found.name;
  return t("objectDefaultName", { id: objId });
}

function normalizePoint(raw, idx) {
  const frame = Number(raw.frame ?? raw.frame_index ?? raw.frame_idx ?? 0);
  const objectId = Number(raw.object_id ?? raw.obj_id ?? 0);
  const positive =
    typeof raw.positive === "boolean"
      ? raw.positive
      : typeof raw.label === "number"
        ? raw.label > 0
        : Boolean(raw.positive);
  return {
    id: raw.id ?? idx,
    frame,
    object_id: objectId,
    positive,
    x: Number(raw.x ?? 0),
    y: Number(raw.y ?? 0),
  };
}

function getNormalizedPoints() {
  return (state.points || []).map(normalizePoint);
}

function getTotalFrames() {
  return Math.max(0, Number(state.session?.source?.total_frames ?? 0));
}

function getMaxFrame() {
  const tot = getTotalFrames();
  return tot > 0 ? tot - 1 : 0;
}

function clampFrame(f) {
  const n = Math.round(Number(f) || 0);
  return Math.max(0, Math.min(getMaxFrame(), n));
}

function safeCopy(text) {
  if (!text) return Promise.resolve(false);
  if (navigator.clipboard && navigator.clipboard.writeText) {
    return navigator.clipboard.writeText(text).then(() => true).catch(() => false);
  }
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return Promise.resolve(ok);
  } catch (_) {
    return Promise.resolve(false);
  }
}

function showToast(message, kind = "info", durationMs = 3200) {
  const node = el("div", {
    className: `toast ${kind === "ok" ? "is-ok" : kind === "warn" ? "is-warn" : kind === "err" ? "is-err" : ""}`,
    textContent: message,
  });
  els.toastContainer.appendChild(node);
  window.setTimeout(() => {
    node.style.transition = "opacity 200ms";
    node.style.opacity = "0";
    window.setTimeout(() => node.remove(), 220);
  }, durationMs);
}

function getModelInfo(key) {
  const live = state.modelsCatalog.find((m) => m.key === key);
  if (live) return live;
  const fb = MODEL_META_FALLBACK[key];
  return {
    key,
    display_name: fb?.display_name || key,
    license_id: fb?.license_id || "",
    license: fb?.license_id || "",
    non_commercial: Boolean(fb?.non_commercial),
    downloaded: false,
    size_bytes: 0,
  };
}

function inferViewParam() {
  if (state.bgPreview) {
    if (state.viewMode.startsWith("matting")) return "matting_bgcolor";
    return "seg_bgcolor";
  }
  return state.viewMode;
}

// ---------- API Client ----------

class ApiError extends Error {
  constructor(status, data, message) {
    super(message || data?.error || `HTTP ${status}`);
    this.status = status;
    this.data = data || {};
    this.code = data?.code || "";
  }
}

async function apiRequest(path, options = {}) {
  const { method = "GET", body = undefined, requireAuth = true } = options;
  const headers = {};
  if (requireAuth && state.token) {
    headers["X-YZSR-Token"] = state.token;
  }
  if (body !== undefined) {
    headers["Content-Type"] = "application/json";
  }

  let resp;
  try {
    resp = await fetch(path, {
      method,
      headers,
      body: body !== undefined ? JSON.stringify(body) : undefined,
      cache: "no-store",
    });
  } catch (err) {
    showToast(t("errNetwork"), "err", 4500);
    throw new ApiError(0, { code: "network_error" }, err?.message || t("errNetwork"));
  }

  let data = null;
  const ct = resp.headers.get("content-type") || "";
  if (ct.includes("application/json")) {
    try {
      data = await resp.json();
    } catch (_) {
      data = null;
    }
  } else {
    try {
      const txt = await resp.text();
      data = txt ? { error: txt } : null;
    } catch (_) {
      data = null;
    }
  }

  if (resp.status === 401) {
    showToast(t("errUnauthorized"), "err", 5500);
  }

  if (!resp.ok || (data && data.ok === false)) {
    throw new ApiError(resp.status, data || {}, data?.error || `HTTP ${resp.status}`);
  }
  return data;
}

// ---------- Gates (403 NC Consent & 409 Model Missing) ----------

function openNcConsentModal(requiredLicenses, modelKeys) {
  return new Promise((resolve) => {
    state.pendingNcResolve = resolve;
    const names = (modelKeys || []).map((k) => {
      const m = getModelInfo(k);
      return `${m.display_name || k} (${k})`;
    });
    els.ncModelsList.textContent = names.length ? names.join(", ") : "—";

    clearEl(els.ncLicensesList);
    const licList = requiredLicenses && requiredLicenses.length ? requiredLicenses : ["s-lab-1.0"];
    for (const lic of licList) {
      els.ncLicensesList.appendChild(
        el("div", { className: "field-row", style: "justify-content:flex-start;gap:8px" }, [
          el("span", { className: "tag tag-nc mono", textContent: lic }),
          el("span", { style: "color:var(--text-secondary);font-size:11px", textContent: i18n.licenseDescription(lic) }),
        ])
      );
    }

    els.modalNc.classList.remove("hidden");
  });
}

function closeNcModal(accepted) {
  els.modalNc.classList.add("hidden");
  const resolve = state.pendingNcResolve;
  state.pendingNcResolve = null;
  if (resolve) resolve(Boolean(accepted));
}

function openMissingModelsModal(missingKeys) {
  return new Promise((resolve) => {
    state.pendingMissingResolve = resolve;
    clearEl(els.missingModelsList);
    let totalBytes = 0;

    for (const key of missingKeys) {
      const info = getModelInfo(key);
      totalBytes += Number(info.size_bytes) || 0;
      els.missingModelsList.appendChild(
        el("div", { className: "field-row" }, [
          el("div", { style: "display:flex;align-items:center;gap:6px;min-width:0" }, [
            el("span", { style: "font-weight:600;color:var(--text-primary)", textContent: info.display_name || key }),
            el("span", { className: "mono", style: "font-size:10px;color:var(--text-muted)", textContent: key }),
            info.non_commercial
              ? el("span", { className: "tag tag-nc", textContent: info.license_id || t("badgeNCShort") })
              : el("span", { className: "tag tag-open", textContent: info.license_id || t("badgeOpen") }),
          ]),
          el("span", { className: "mono", style: "font-size:11px;color:var(--text-secondary)", textContent: formatBytes(info.size_bytes) }),
        ])
      );
    }

    els.missingTotalSize.textContent = totalBytes > 0 ? formatBytes(totalBytes) : "—";
    els.missingModelsDir.textContent = state.modelsDir || "—";
    els.missingModelsDir.title = state.modelsDir || "";
    els.modalMissing.classList.remove("hidden");
  });
}

function closeMissingModal(confirmed) {
  els.modalMissing.classList.add("hidden");
  const resolve = state.pendingMissingResolve;
  state.pendingMissingResolve = null;
  if (resolve) resolve(Boolean(confirmed));
}

async function executeWithGates(actionFn, meta = {}, depth = 0) {
  if (depth > 4) {
    throw new Error("Exceeded retry limit for license/download gates");
  }
  try {
    return await actionFn({ acceptNc: Boolean(meta.acceptNc) });
  } catch (err) {
    if (err instanceof ApiError && err.status === 403 && err.code === "license_consent_required") {
      const modelKeys = err.data?.missing_models || err.data?.models || meta.modelKeys || [];
      let reqLicenses = err.data?.required_licenses || [];
      if (!reqLicenses.length && modelKeys.length) {
        const set = new Set();
        for (const k of modelKeys) {
          const info = getModelInfo(k);
          if (info.non_commercial && info.license_id) set.add(info.license_id);
        }
        reqLicenses = Array.from(set);
      }
      const agreed = await openNcConsentModal(reqLicenses, modelKeys);
      if (!agreed) return null;

      await apiRequest("/api/models/consent", {
        method: "POST",
        body: { license_ids: reqLicenses, accepted: true },
      });
      showToast(t("toastConsentSaved"), "ok");
      await refreshModels();
      return executeWithGates(actionFn, { ...meta, acceptNc: true }, depth + 1);
    }

    if (err instanceof ApiError && err.status === 409 && err.code === "model_not_downloaded") {
      const missingKeys = err.data?.missing_models || meta.modelKeys || [];
      if (!missingKeys.length) {
        showToast(err.message, "err");
        return null;
      }
      const ok = await openMissingModelsModal(missingKeys);
      if (!ok) return null;

      const dlResp = await executeWithGates(
        ({ acceptNc }) =>
          apiRequest("/api/models/download", {
            method: "POST",
            body: { keys: missingKeys, accept_nc_license: acceptNc },
          }),
        { modelKeys: missingKeys, acceptNc: meta.acceptNc },
        depth + 1
      );
      if (!dlResp || !dlResp.job) return null;
      const doneJob = await trackJob(dlResp.job, { wait: true });
      await refreshModels();
      if (!doneJob || doneJob.status !== "completed") {
        return null;
      }
      return executeWithGates(actionFn, { ...meta, acceptNc: meta.acceptNc }, depth + 1);
    }

    showToast(err?.message || String(err), "err", 4800);
    return null;
  }
}

// ---------- Job Progress Manager ----------

function isJobActive(job) {
  if (!job) return false;
  return job.status === "queued" || job.status === "running" || job.status === "cancelling" || job.status === "pending";
}

function isLoadJob(job) {
  return Boolean(job && String(job.kind || "").toLowerCase().includes("load"));
}

function isLoadJobActive(job = state.activeJob) {
  return isJobActive(job) && isLoadJob(job);
}

function isLoadingClip() {
  return state.isStartingLoad || isLoadJobActive(state.activeJob);
}

function basenameOfPath(p) {
  const s = String(p || "").trim();
  if (!s) return "";
  const parts = s.split(/[\\/]/);
  return parts[parts.length - 1] || s;
}

function computeJobPercent(job) {
  const pctRaw = Number(job?.progress);
  if (!Number.isFinite(pctRaw)) return 0;
  if (pctRaw <= 1 && pctRaw > 0) return Math.round(pctRaw * 100);
  return Math.max(0, Math.min(100, Math.round(pctRaw)));
}

function loadLivePreviewFrame0() {
  if (!state.sessionId || !state.token || state.loadPreviewShown || state.loadPreviewInFlight) return;
  state.loadPreviewInFlight = true;
  const qs = new URLSearchParams({
    session_id: state.sessionId,
    frame: "0",
    view: "source",
    object_id: "-1",
    show_masks: "0",
    show_outlines: "0",
    max_dim: "0",
    preview: "1",
    _t: String(Date.now()),
    token: state.token,
  });
  const img = new Image();
  img.decoding = "async";
  img.onload = () => {
    state.loadPreviewInFlight = false;
    if (!isLoadingClip() && state.session?.status?.loaded) return;
    if (img.naturalWidth > 0 && img.naturalHeight > 0) {
      state.img = img;
      state.imgW = img.naturalWidth;
      state.imgH = img.naturalHeight;
      state.loadPreviewShown = true;
      state.hasFittedOnce = true;
      els.hudFrameInfo.textContent = `${state.imgW}×${state.imgH}`;
      fitCanvas();
      updateLoadOverlayUI();
    }
  };
  img.onerror = () => {
    state.loadPreviewInFlight = false;
  };
  img.src = `/api/session/frame?${qs.toString()}`;
}

function updateLoadOverlayUI() {
  const loading = isLoadingClip();
  const job = isLoadJobActive(state.activeJob) ? state.activeJob : null;

  // Prevent duplicate load submissions while decoding
  els.btnEmptyBrowse.disabled = loading;
  els.btnBrowseClip.disabled = loading;
  els.btnLoadClip.disabled = loading;
  els.inputSourcePath.disabled = loading;

  if (!loading) {
    els.stageLoadingOverlay.classList.add("hidden");
    els.stageBgDecodePill.classList.add("hidden");
    const loaded = Boolean(state.session?.status?.loaded && state.session?.source?.total_frames > 0);
    els.emptyStage.classList.toggle("hidden", loaded);
    return;
  }

  // Never show "No Clip Loaded" while a clip is actively importing
  els.emptyStage.classList.add("hidden");
  els.clipMissingAlert.textContent = t("clipAlertLoading");
  els.clipMissingAlert.classList.remove("hidden");

  const clipPath = state.loadingClipPath || state.hostContext?.source_path || state.session?.source?.path || els.inputSourcePath.value || "";
  const clipName = basenameOfPath(clipPath);
  const tot = Number(job?.total_frames) || 0;
  const cur = Number(job?.current_frame) || 0;
  const pct = job ? computeJobPercent(job) : 0;
  const indeterminate = !job || (tot <= 0 && pct <= 0);
  const cancelling = job?.status === "cancelling";

  // Trigger one-time frame-0 preview once daemon writes frame 0
  if (
    job &&
    !state.loadPreviewShown &&
    !state.loadPreviewInFlight &&
    (job.preview_ready || job.result?.preview_ready || cur >= 1)
  ) {
    loadLivePreviewFrame0();
  }

  if (state.loadPreviewShown) {
    els.stageLoadingOverlay.classList.add("hidden");
    els.stageBgDecodePill.classList.remove("hidden");
    els.stageBgDecodeText.textContent = cancelling
      ? t("jobCancelling")
      : tot > 0
        ? t("loadingBgDecode", { cur, tot, pct })
        : t("loadingBgDecodeInit");
    els.stageBgDecodeFill.classList.toggle("indeterminate", indeterminate);
    els.stageBgDecodeFill.style.width = indeterminate ? "40%" : `${pct}%`;
    els.btnBgDecodeCancel.disabled = !job || cancelling;
  } else {
    els.stageBgDecodePill.classList.add("hidden");
    els.stageLoadingOverlay.classList.remove("hidden");
    els.loadingClipFile.textContent = clipName || "—";
    els.loadingClipFile.title = clipPath;
    els.loadingProgressFill.classList.toggle("indeterminate", indeterminate);
    els.loadingProgressFill.style.width = indeterminate ? "35%" : `${pct}%`;
    els.loadingProgressMeta.textContent = cancelling
      ? t("jobCancelling")
      : tot > 0
        ? t("loadingClipProgress", { cur, tot, pct })
        : job?.message || t("loadingClipOpening");
    els.btnLoadingCancel.disabled = !job || cancelling;
  }
}

function renderJobBar(job) {
  if (!job) {
    els.jobBar.classList.add("hidden");
    updateLoadOverlayUI();
    return;
  }
  els.jobBar.classList.remove("hidden", "is-error", "is-done");
  const active = isJobActive(job);

  if (job.status === "failed" || job.status === "error") {
    els.jobBar.classList.add("is-error");
  } else if (job.status === "completed") {
    els.jobBar.classList.add("is-done");
  }

  let stageLabel = job.stage || job.kind || job.status || "";
  if (job.status === "cancelling") stageLabel = t("jobCancelling");
  else if (job.status === "cancelled") stageLabel = t("jobCancelled");
  else if (job.status === "completed") stageLabel = t("jobCompleted");
  else if (job.status === "failed" || job.status === "error") stageLabel = t("jobFailed");
  els.jobStage.textContent = String(stageLabel).toUpperCase();

  els.jobMsg.textContent = job.error || job.message || "";

  const pctRaw = Number(job.progress);
  const pct = computeJobPercent(job);

  if (active && (!Number.isFinite(pctRaw) || pctRaw === 0) && !job.total_bytes && !job.total_frames) {
    els.jobFill.classList.add("indeterminate");
    els.jobPct.textContent = "…";
  } else {
    els.jobFill.classList.remove("indeterminate");
    els.jobFill.style.width = `${job.status === "completed" ? 100 : pct}%`;
    els.jobPct.textContent = `${job.status === "completed" ? 100 : pct}%`;
  }

  // Frames
  if (job.total_frames > 0) {
    els.jobFrames.textContent = t("jobFrameProgress", { cur: job.current_frame ?? 0, tot: job.total_frames });
  } else {
    els.jobFrames.textContent = "";
  }

  // Bytes + EMA speed + ETA
  const dl = Number(job.downloaded_bytes) || 0;
  const tot = Number(job.total_bytes) || 0;
  if (tot > 0 || dl > 0) {
    els.jobBytes.textContent = tot > 0 ? `${formatBytes(dl)} / ${formatBytes(tot)}` : formatBytes(dl);

    // Use daemon speed_bps if present; fallback to client-side EMA
    let speedBps = Number(job.speed_bps) || 0;
    const now = performance.now();
    if (speedBps <= 0 && active && dl > 0) {
      if (state.lastByteSample && dl >= state.lastByteSample.bytes && now > state.lastByteSample.t + 150) {
        const inst = ((dl - state.lastByteSample.bytes) * 1000) / (now - state.lastByteSample.t);
        state.clientSpeedEma = state.clientSpeedEma > 0 ? 0.3 * inst + 0.7 * state.clientSpeedEma : inst;
        state.lastByteSample = { bytes: dl, t: now };
      } else if (!state.lastByteSample) {
        state.lastByteSample = { bytes: dl, t: now };
      }
      speedBps = state.clientSpeedEma;
    }

    els.jobSpeed.textContent = speedBps > 0 ? `${formatBytes(speedBps)}/s` : "";
    if (active && tot > dl && speedBps > 0) {
      els.jobEta.textContent = t("jobEta", { eta: formatEta((tot - dl) / speedBps) });
    } else {
      els.jobEta.textContent = "";
    }
  } else {
    els.jobBytes.textContent = "";
    els.jobSpeed.textContent = "";
    els.jobEta.textContent = "";
  }

  els.btnJobCancel.classList.toggle("hidden", !active);
  els.btnJobCancel.disabled = job.status === "cancelling";
  els.btnJobDismiss.classList.toggle("hidden", active);
  updateLoadOverlayUI();
}

function resolveJobWaiter(job) {
  const waiter = state.jobWaiters.get(job.id);
  if (waiter) {
    state.jobWaiters.delete(job.id);
    waiter.resolve(job);
  }
}

async function onJobFinished(job) {
  if (state.jobPollTimer) {
    window.clearTimeout(state.jobPollTimer);
    state.jobPollTimer = null;
  }
  state.lastByteSample = null;
  state.clientSpeedEma = 0;

  const wasLoad = isLoadJob(job);
  if (wasLoad) {
    state.isStartingLoad = false;
    state.loadingClipPath = "";
  }

  renderJobBar(job);
  resolveJobWaiter(job);

  if (job.status === "completed") {
    const kind = String(job.kind || "").toLowerCase();
    if (kind.includes("setup") || kind.includes("bootstrap")) {
      showToast(t("toastSetupDone"), "ok");
      await refreshHealth();
    } else if (kind.includes("download")) {
      await refreshModels();
    } else if (kind.includes("load")) {
      showToast(t("toastClipLoaded"), "ok");
      await refreshSessionState();
      const targetFrame = clampFrame(state.hostContext?.current_frame ?? 0);
      const keepFit = state.loadPreviewShown;
      state.loadPreviewShown = false;
      state.loadPreviewInFlight = false;
      state.currentFrame = targetFrame;
      if (!keepFit) state.hasFittedOnce = false;
      renderTimeline();
      requestFrame(targetFrame);
    } else if (kind.includes("track") || kind.includes("propagate")) {
      await refreshSessionState();
      state.viewMode = "seg_edit";
      syncViewTabs();
      requestFrame(state.currentFrame);
    } else if (kind.includes("matting")) {
      await refreshSessionState();
      state.viewMode = "matting_cutout";
      syncViewTabs();
      requestFrame(state.currentFrame);
    } else if (kind.includes("removal")) {
      await refreshSessionState();
      state.viewMode = "removal";
      syncViewTabs();
      requestFrame(state.currentFrame);
    } else if (kind.includes("export")) {
      const outPath =
        job.result?.output_file ||
        job.result?.output_dir ||
        job.result?.first_file ||
        job.result?.output_path ||
        job.result?.path ||
        els.inputExportDir.value ||
        "";
      els.exportLastResult.textContent = `${t("exportLastResult")}: ${outPath}`;
      els.exportLastResult.classList.remove("hidden");
      showToast(t("toastExportDone", { path: outPath }), "ok", 4500);
    } else {
      await refreshSessionState();
      requestFrame(state.currentFrame);
    }

    if (state.jobDismissTimer) window.clearTimeout(state.jobDismissTimer);
    state.jobDismissTimer = window.setTimeout(() => {
      if (!isJobActive(state.activeJob)) {
        els.jobBar.classList.add("hidden");
      }
    }, 4500);
  } else if (job.status === "failed" || job.status === "error") {
    if (wasLoad) {
      state.loadPreviewShown = false;
      state.loadPreviewInFlight = false;
      updateLoadOverlayUI();
    }
    showToast(job.error || job.message || t("jobFailed"), "err", 5500);
  } else if (job.status === "cancelled") {
    if (wasLoad) {
      state.loadPreviewShown = false;
      state.loadPreviewInFlight = false;
      updateLoadOverlayUI();
    }
    showToast(t("jobCancelled"), "warn");
  }

  refreshHealth();
}

function scheduleJobPoll(jobId) {
  if (state.jobPollTimer) window.clearTimeout(state.jobPollTimer);
  state.jobPollTimer = window.setTimeout(async () => {
    try {
      const resp = await apiRequest(`/api/job?id=${encodeURIComponent(jobId)}`);
      const job = resp?.job;
      if (!job) return;
      state.activeJob = job;
      if (isJobActive(job)) {
        renderJobBar(job);
        scheduleJobPoll(job.id);
      } else {
        await onJobFinished(job);
      }
    } catch (_) {
      // Transient retry
      if (state.activeJob && isJobActive(state.activeJob)) {
        state.jobPollTimer = window.setTimeout(() => scheduleJobPoll(jobId), 1200);
      }
    }
  }, 420);
}

function trackJob(job, { wait = false } = {}) {
  if (!job || !job.id) return Promise.resolve(null);
  if (state.jobDismissTimer) {
    window.clearTimeout(state.jobDismissTimer);
    state.jobDismissTimer = null;
  }
  state.activeJob = job;
  state.lastByteSample = null;
  state.clientSpeedEma = 0;
  renderJobBar(job);

  if (!isJobActive(job)) {
    onJobFinished(job);
    return Promise.resolve(job);
  }

  scheduleJobPoll(job.id);

  if (!wait) return Promise.resolve(job);
  return new Promise((resolve, reject) => {
    state.jobWaiters.set(job.id, { resolve, reject });
  });
}

async function cancelActiveJob() {
  if (!state.activeJob || !isJobActive(state.activeJob)) return;
  try {
    els.btnJobCancel.disabled = true;
    await apiRequest("/api/job/cancel", {
      method: "POST",
      body: { id: state.activeJob.id },
    });
    state.activeJob.status = "cancelling";
    renderJobBar(state.activeJob);
  } catch (err) {
    els.btnJobCancel.disabled = false;
    showToast(err?.message || "Cancel failed", "err");
  }
}

// ---------- Data Refresh ----------

async function refreshHealth() {
  try {
    const h = await apiRequest("/health", { requireAuth: Boolean(state.token) });
    state.health = h;
    renderHealthUI();
  } catch (_) {
    state.health = null;
    renderHealthUI();
  }
}

function renderHealthUI() {
  const h = state.health;
  els.daemonPill.classList.remove("is-ok", "is-warn", "is-err", "is-busy");
  if (!h) {
    els.daemonPill.classList.add("is-err");
    els.daemonPillText.textContent = t("statusOffline");
    els.runtimeBanner.classList.add("hidden");
    return;
  }

  const runtimeReady = Boolean(h.runtime_ready ?? h.sammie_ready ?? h.mock);
  if (h.busy) {
    els.daemonPill.classList.add("is-busy");
  } else if (!runtimeReady) {
    els.daemonPill.classList.add("is-warn");
  } else {
    els.daemonPill.classList.add("is-ok");
  }

  const parts = [];
  if (h.mock) {
    parts.push(t("statusMock"));
  } else if (h.device) {
    parts.push(String(h.device).toUpperCase());
  }
  if (h.gpu_name && !h.mock) {
    const shortGpu = String(h.gpu_name).replace(/^NVIDIA\s+GeForce\s+/i, "").trim();
    parts.push(shortGpu);
  } else if (!h.mock && !h.gpu_name) {
    parts.push(runtimeReady ? t("statusReady") : t("statusRuntimeMissing"));
  }
  if (h.busy) parts.push(t("statusBusy"));
  els.daemonPillText.textContent = parts.join(" · ") || t("statusReady");

  if (els.brandVer && h.version) {
    els.brandVer.textContent = `v${h.version}`;
  }
  const tooltipLines = [`Daemon v${h.version || "0.1.1"} · Sammie ${h.sammie_version || "2.5.1"}`];
  if (h.vram_total_mb > 0) {
    tooltipLines.push(`VRAM: ${Math.round(h.vram_free_mb || 0)} / ${Math.round(h.vram_total_mb)} MB free`);
  }
  els.daemonPill.title = tooltipLines.join("\n");

  els.runtimeBanner.classList.toggle("hidden", runtimeReady);
}

async function refreshModels() {
  if (!state.token) return;
  try {
    const data = await apiRequest("/api/models");
    state.modelsCatalog = Array.isArray(data?.models) ? data.models : [];
    state.modelsDir = data?.models_dir || "";
    state.acceptedNcLicenses = data?.accepted_nc_licenses || {};
    const installedCount = state.modelsCatalog.filter((m) => m.downloaded).length;
    els.modelsCountBadge.textContent = `${installedCount}/${state.modelsCatalog.length || 13}`;
    updateModelBadges();
    if (!els.modalModels.classList.contains("hidden")) {
      renderModelsModal();
    }
  } catch (_) {
    // non-fatal
  }
}

function updateModelBadges() {
  const samKey = els.selectSamModel.value;
  const samInfo = getModelInfo(samKey);
  els.trackModelBadge.textContent = samInfo.downloaded ? `${t("badgeInstalled")} · Apache-2.0` : `${t("badgeMissing")} · Apache-2.0`;
  els.trackModelBadge.className = `tag ${samInfo.downloaded ? "tag-ok" : "tag-open"}`;

  const matModel = els.selectMattingModel.value;
  const matKeys = ACTION_MODELS[matModel] || [];
  const matAllDone = matKeys.length && matKeys.every((k) => getModelInfo(k).downloaded);
  els.matteModelBadge.textContent = matAllDone ? `${t("badgeInstalled")} · ${t("badgeNCShort")}` : t("badgeNC");
  els.matteModelBadge.className = `tag ${matAllDone ? "tag-ok" : "tag-nc"}`;

  const remMethod = els.selectRemovalMethod.value;
  const remKeys = ACTION_MODELS[remMethod] || [];
  const remAllDone = remKeys.length && remKeys.every((k) => getModelInfo(k).downloaded);
  els.removalModelBadge.textContent = remAllDone ? `${t("badgeInstalled")} · ${t("badgeNCShort")}` : t("badgeNC");
  els.removalModelBadge.className = `tag ${remAllDone ? "tag-ok" : "tag-nc"}`;
}

async function attachOrDiscoverSession() {
  if (!state.token) {
    renderSessionUI();
    return;
  }

  if (state.sessionId) {
    try {
      const data = await apiRequest("/api/session/attach", {
        method: "POST",
        body: { session_id: state.sessionId },
      });
      applySessionPayload(data);
      return;
    } catch (err) {
      showToast(err?.message || "Failed to attach session", "err");
      return;
    }
  }

  // No session query param -> check existing sessions
  try {
    const list = await apiRequest("/api/sessions");
    const items = list?.sessions || [];
    if (items.length > 0) {
      state.sessionId = items[0].session_id;
      const data = await apiRequest("/api/session/attach", {
        method: "POST",
        body: { session_id: state.sessionId },
      });
      applySessionPayload(data);
    } else {
      showToast(t("errNoSession"), "warn", 5000);
      renderSessionUI();
    }
  } catch (_) {
    renderSessionUI();
  }
}

async function refreshSessionState() {
  if (!state.sessionId || !state.token) return;
  try {
    const data = await apiRequest(`/api/session/state?session_id=${encodeURIComponent(state.sessionId)}`);
    applySessionPayload(data);
  } catch (_) {
    // ignore
  }
}

function applySessionPayload(data) {
  if (!data) return;
  const prevSid = state.storageInfo?.last_session_id || "";
  state.session = data.session || state.session;
  state.points = Array.isArray(data.points) ? data.points : [];
  if (data.host_context !== undefined) state.hostContext = data.host_context;

  const s = state.session || {};
  const hc = state.hostContext || {};
  const storageMode = data.storage_mode || s.storage_mode || hc.storage_mode || (hc.project_dir || s.project_dir ? "project" : "temp");
  const storageDir = data.storage_dir || s.storage_dir || hc.storage_dir || "";
  const framesCacheDir = data.frames_cache_dir || s.frames_cache_dir || "";
  const projectPath = data.project_path ?? s.project_path ?? hc.project_path ?? "";
  const projectDir = data.project_dir ?? s.project_dir ?? hc.project_dir ?? "";
  const defaultExportDir = data.default_export_dir || s.default_export_dir || hc.default_export_dir || "";
  const activeSid = s.session_id || state.sessionId || "";

  state.storageInfo = {
    storage_mode: storageMode === "project" ? "project" : "temp",
    storage_dir: storageDir,
    frames_cache_dir: framesCacheDir,
    project_path: projectPath,
    project_dir: projectDir,
    default_export_dir: defaultExportDir,
    last_session_id: activeSid,
  };

  // Auto-fill Export tab output directory when empty or when switching sessions
  if (defaultExportDir) {
    const switchedSession = activeSid && activeSid !== prevSid;
    if (!els.inputExportDir.value.trim() || switchedSession || state.exportDirAutoFilledFor !== activeSid) {
      els.inputExportDir.value = defaultExportDir;
      state.exportDirAutoFilledFor = activeSid;
    }
  } else if (activeSid && activeSid !== prevSid) {
    state.exportDirAutoFilledFor = "";
  }

  if (
    !initialLangParam &&
    !savedLang &&
    state.hostContext?.lang &&
    (state.hostContext.lang === "zh" || state.hostContext.lang === "en") &&
    state.hostContext.lang !== i18n.getLang()
  ) {
    i18n.setLang(state.hostContext.lang);
    applyStaticI18n();
  }

  if (state.session) {
    if (typeof state.session.active_object_id === "number") {
      state.activeObjectId = Math.max(0, Math.min(7, state.session.active_object_id));
    }
    syncInspectorInputsFromSession(state.session);
  }

  state.currentFrame = clampFrame(state.currentFrame);
  renderSessionUI();
  renderObjectsBar();
  renderTimeline();
  renderExportObjects();
  updateModelBadges();

  if (data.active_job && isJobActive(data.active_job)) {
    trackJob(data.active_job);
  }
}

function syncInspectorInputsFromSession(s) {
  if (!s) return;
  if (s.sam_model) els.selectSamModel.value = s.sam_model;
  if (s.matting_model) els.selectMattingModel.value = s.matting_model;
  if (s.removal_method) {
    els.selectRemovalMethod.value = s.removal_method;
    syncRemovalParamVisibility();
  }
  els.inputInPoint.value = String(s.in_point ?? 0);
  els.inputOutPoint.value = String(s.out_point ?? getMaxFrame());

  const c = s.cleanup || {};
  els.rangeHoles.value = String(c.holes ?? 0);
  els.valHoles.textContent = String(c.holes ?? 0);
  els.rangeDots.value = String(c.dots ?? 0);
  els.valDots.textContent = String(c.dots ?? 0);
  els.rangeBorderFix.value = String(c.border_fix ?? 0);
  els.valBorderFix.textContent = String(c.border_fix ?? 0);
  els.rangeGrow.value = String(c.grow ?? 0);
  els.valGrow.textContent = String(c.grow ?? 0);
  els.chkAntialias.checked = Boolean(c.antialias);
  els.rangeMatanyGrow.value = String(c.matany_grow ?? 0);
  els.valMatanyGrow.textContent = String(c.matany_grow ?? 0);
  els.rangeMatanyGamma.value = String(c.matany_gamma ?? 1.0);
  els.valMatanyGamma.textContent = Number(c.matany_gamma ?? 1.0).toFixed(2);

  const st = s.settings || {};
  if (st.matany_res) els.selectMatanyRes.value = String(st.matany_res);
  if (st.matany_overlap !== undefined) els.inputMatanyOverlap.value = String(st.matany_overlap);
  if (st.matany_chunk !== undefined) {
    els.rangeMatanyChunk.value = String(st.matany_chunk);
    els.valMatanyChunk.textContent = String(st.matany_chunk);
  }
  els.chkMatanyCombined.checked = Boolean(st.matany_combined);
  if (st.inpaint_grow !== undefined) {
    els.rangeInpaintGrow.value = String(st.inpaint_grow);
    els.valInpaintGrow.textContent = String(st.inpaint_grow);
  }
  if (st.minimax_steps !== undefined) {
    els.rangeMinimaxSteps.value = String(st.minimax_steps);
    els.valMinimaxSteps.textContent = String(st.minimax_steps);
  }
  if (st.minimax_resolution) els.selectMinimaxRes.value = String(st.minimax_resolution);
  els.chkMinimaxTiling.checked = Boolean(st.minimax_vae_tiling);
  if (st.propainterx_resolution) els.selectPropainterxRes.value = String(st.propainterx_resolution);
  if (Array.isArray(st.bgcolor)) {
    state.bgColorHex = rgbToHex(st.bgcolor);
    els.inputBgColor.value = state.bgColorHex;
  }
}

function renderSessionUI() {
  const s = state.session;
  const hc = state.hostContext;
  els.sessionPill.classList.remove("is-ok", "is-warn", "is-err");

  if (!s && !state.sessionId) {
    els.sessionPill.classList.add("is-err");
    els.sessionPillText.textContent = t("statusNoSession");
    els.sessionPillRev.textContent = "";
  } else {
    const sid = s?.session_id || state.sessionId;
    const rev = s?.revision ?? 0;
    const shortSid = sid.length > 14 ? `${sid.slice(0, 12)}…` : sid;
    els.sessionPill.classList.add(s?.status?.loaded ? "is-ok" : "is-warn");
    els.sessionPillText.textContent = s?.status?.loaded ? `${t("statusSynced")} · ${shortSid}` : shortSid;
    els.sessionPillRev.textContent = t("statusSessionRev", { rev });
    els.sessionPill.title = `${sid}\n${t("copySessionTooltip")}`;
  }

  const loaded = Boolean(s?.status?.loaded && s?.source?.total_frames > 0);
  const src = s?.source || {};
  const missingReason = hc?.source_missing_reason || null;

  els.clipStatusTag.textContent = loaded ? t("statusSynced") : t("clipNotLoaded");
  els.clipStatusTag.className = `tag ${loaded ? "tag-ok" : "tag-nc"}`;

  els.metaLayer.textContent = hc?.layer_name || "—";
  els.metaSession.textContent = s?.session_id || state.sessionId || "—";
  els.metaSession.title = s?.session_id || state.sessionId || "";

  const srcPath = src.path || hc?.source_path || "";
  els.metaPath.textContent = srcPath || "—";
  els.metaPath.title = srcPath;
  if (!els.inputSourcePath.value && srcPath) {
    els.inputSourcePath.value = srcPath;
  }

  const w = src.width || hc?.source_width || 0;
  const h = src.height || hc?.source_height || 0;
  els.metaRes.textContent = w > 0 && h > 0 ? `${w} × ${h}` : "—";
  const fps = Number(src.fps || hc?.source_fps || hc?.comp_fps || 0);
  els.metaFps.textContent = fps > 0 ? fps.toFixed(fps % 1 === 0 ? 0 : 2) : "—";
  els.tlFps.textContent = fps > 0 ? `${fps.toFixed(fps % 1 === 0 ? 0 : 2)} fps` : "";
  els.metaFrames.textContent = loaded ? String(src.total_frames) : "0";

  const inSec = Number(src.layer_in_sec ?? hc?.layer_in_sec ?? 0);
  const durSec = Number(src.layer_duration_sec ?? hc?.layer_duration_sec ?? 0);
  els.metaTrim.textContent = durSec > 0 ? `${inSec.toFixed(2)}s + ${durSec.toFixed(2)}s` : "—";
  els.metaStartFrame.textContent = String(src.source_start_frame ?? 0);

  // Project-side portable storage status
  const si = state.storageInfo || {};
  const isProjectMode = si.storage_mode === "project";
  els.clipStorageBadge.textContent = isProjectMode ? t("storageModeProject") : t("storageModeTemp");
  els.clipStorageBadge.className = `tag ${isProjectMode ? "tag-ok" : "tag-missing"}`;
  els.clipStorageBadge.title = isProjectMode ? t("storageModeProjectHint") : t("storageModeTempHint");

  const projPath = si.project_path || "";
  els.metaProjectRow.classList.toggle("hidden", !projPath);
  if (projPath) {
    els.metaProject.textContent = basenameOfPath(projPath) || projPath;
    els.metaProject.title = projPath;
  }

  const sdir = si.storage_dir || "";
  els.metaStorageDir.textContent = sdir || "—";
  els.metaStorageDir.title = [
    sdir,
    si.frames_cache_dir ? `Cache: ${si.frames_cache_dir}` : "",
    isProjectMode ? t("storageModeProjectHint") : t("storageModeTempHint"),
  ]
    .filter(Boolean)
    .join("\n");

  const hasOutputs = Boolean(s?.status?.has_masks || s?.status?.has_matting || s?.status?.has_removal);
  els.btnApplyReturn.classList.toggle("is-ready", hasOutputs);

  const loading = isLoadingClip();
  els.emptyStage.classList.toggle("hidden", loaded || loading);
  if (loading) {
    els.clipMissingAlert.textContent = t("clipAlertLoading");
    els.clipMissingAlert.classList.remove("hidden");
  } else if (!loaded) {
    const msg =
      missingReason === "non_footage_layer"
        ? t("sourceMissingNonFootage")
        : t("sourceMissingGeneric");
    els.emptyReasonText.textContent = msg;
    els.clipMissingAlert.textContent = msg;
    els.clipMissingAlert.classList.remove("hidden");
  } else {
    els.clipMissingAlert.classList.add("hidden");
  }
  updateLoadOverlayUI();
}

function renderObjectsBar() {
  clearEl(els.objectChips);
  const pts = getNormalizedPoints();
  for (let id = 0; id < 8; id++) {
    const color = getObjectColor(id);
    const count = pts.filter((p) => p.object_id === id).length;
    const chip = el(
      "button",
      {
        type: "button",
        className: `obj-chip ${state.activeObjectId === id ? "active" : ""}`,
        title: `${getObjectName(id)} (${t("objectPointsCount", { n: count })}) — [${id + 1}]`,
        onclick: () => selectObject(id),
        ondblclick: () => {
          selectObject(id);
          promptRenameObject(id);
        },
      },
      [
        el("span", { className: "obj-swatch", style: `background:${color}` }),
        el("span", { className: "obj-label", textContent: `${id + 1}` }),
        count > 0 ? el("span", { className: "obj-pts", textContent: String(count) }) : null,
      ]
    );
    els.objectChips.appendChild(chip);
  }
  els.btnFilterObj.textContent = state.filterActiveObj ? t("objectFilterActive") : t("objectFilterAll");
  els.btnFilterObj.classList.toggle("btn-primary", state.filterActiveObj);
}

function renderExportObjects() {
  const prev = els.selectExportObject.value || "-1";
  clearEl(els.selectExportObject);
  els.selectExportObject.appendChild(el("option", { value: "-1", textContent: `${t("objectFilterAll")} (-1)` }));
  for (let id = 0; id < 8; id++) {
    const name = getObjectName(id);
    els.selectExportObject.appendChild(el("option", { value: String(id), textContent: `${id}: ${name}` }));
  }
  els.selectExportObject.value = prev;
}

function renderTimeline() {
  const total = getTotalFrames();
  const maxF = getMaxFrame();
  const cur = clampFrame(state.currentFrame);

  els.inputFrame.max = String(maxF);
  els.inputFrame.value = String(cur);
  els.frameTotal.textContent = t("frameCount", { total: maxF });

  const pct = maxF > 0 ? (cur / maxF) * 100 : 0;
  els.scrubberPlayhead.style.left = `${pct}%`;

  const inPt = Math.max(0, Math.min(maxF, Number(state.session?.in_point ?? 0)));
  const outPt = Math.max(inPt, Math.min(maxF, Number(state.session?.out_point ?? maxF)));
  const leftPct = maxF > 0 ? (inPt / maxF) * 100 : 0;
  const rightPct = maxF > 0 ? (outPt / maxF) * 100 : 100;
  els.scrubberRange.style.left = `${leftPct}%`;
  els.scrubberRange.style.width = `${Math.max(0, rightPct - leftPct)}%`;
  els.tlRangeLabel.textContent = `[${inPt}–${outPt}]`;

  // Keyframe / prompt markers
  clearEl(els.scrubberMarkers);
  const pts = getNormalizedPoints();
  const byFrame = new Map();
  for (const p of pts) {
    if (!byFrame.has(p.frame)) byFrame.set(p.frame, new Set());
    byFrame.get(p.frame).add(p.object_id);
  }
  if (maxF > 0) {
    for (const [frame, objSet] of byFrame.entries()) {
      const firstObj = objSet.values().next().value ?? 0;
      const mpct = Math.max(0, Math.min(100, (frame / maxF) * 100));
      els.scrubberMarkers.appendChild(
        el("span", {
          className: "tl-marker",
          style: `left:${mpct}%;background:${getObjectColor(firstObj)}`,
          title: `Frame ${frame}`,
        })
      );
    }
  }

  const framePts = pts.filter((p) => p.frame === cur).length;
  els.tlPointsBadge.textContent = `${t("pointsSummary", { count: pts.length })} (${framePts})`;
  els.btnPlay.title = state.playing ? t("pauseTooltip") : t("playTooltip");
  els.iconPlay.classList.toggle("hidden", state.playing);
  els.iconPause.classList.toggle("hidden", !state.playing);
}

// ---------- Canvas Frame Loading & Rendering ----------

function buildFrameUrl(frame) {
  const qs = new URLSearchParams({
    session_id: state.sessionId,
    frame: String(frame),
    view: inferViewParam(),
    object_id: String(state.filterActiveObj ? state.activeObjectId : -1),
    show_masks: state.showMasks ? "1" : "0",
    show_outlines: state.showOutlines ? "1" : "0",
    max_dim: "0",
    rev: String(state.session?.revision ?? 0),
    token: state.token,
  });
  return `/api/session/frame?${qs.toString()}`;
}

function requestFrame(frame) {
  const total = getTotalFrames();
  if (!state.sessionId || !state.token || total <= 0) {
    state.img = null;
    state.imgW = 0;
    state.imgH = 0;
    els.hudFrameInfo.textContent = "0×0";
    renderCanvas();
    return Promise.resolve(false);
  }

  const target = clampFrame(frame);
  const seq = ++state.frameReqSeq;
  els.frameLoading.classList.remove("hidden");
  els.frameLoadingText.textContent = String(target);

  return new Promise((resolve) => {
    const img = new Image();
    img.decoding = "async";
    img.onload = () => {
      if (seq !== state.frameReqSeq) {
        resolve(false);
        return;
      }
      const dimsChanged = img.naturalWidth !== state.imgW || img.naturalHeight !== state.imgH;
      state.img = img;
      state.imgW = img.naturalWidth;
      state.imgH = img.naturalHeight;
      els.hudFrameInfo.textContent = `${state.imgW}×${state.imgH}`;
      if (!state.hasFittedOnce || dimsChanged) {
        fitCanvas();
        state.hasFittedOnce = true;
      } else {
        renderCanvas();
      }
      els.frameLoading.classList.add("hidden");
      resolve(true);
    };
    img.onerror = () => {
      if (seq === state.frameReqSeq) {
        els.frameLoading.classList.add("hidden");
      }
      resolve(false);
    };
    img.src = buildFrameUrl(target);
  });
}

function resizeCanvasToStage() {
  const rect = els.canvasStage.getBoundingClientRect();
  const dpr = Math.max(1, window.devicePixelRatio || 1);
  const w = Math.max(1, Math.round(rect.width));
  const h = Math.max(1, Math.round(rect.height));
  if (els.canvas.width !== Math.round(w * dpr) || els.canvas.height !== Math.round(h * dpr)) {
    els.canvas.width = Math.round(w * dpr);
    els.canvas.height = Math.round(h * dpr);
  }
  return { w, h, dpr };
}

function fitCanvas() {
  const { w, h } = resizeCanvasToStage();
  if (!state.imgW || !state.imgH) {
    state.zoom = 1;
    state.panX = 0;
    state.panY = 0;
    updateZoomReadout();
    renderCanvas();
    return;
  }
  const pad = 20;
  const zx = Math.max(0.05, (w - pad * 2) / state.imgW);
  const zy = Math.max(0.05, (h - pad * 2) / state.imgH);
  state.zoom = Math.min(zx, zy, 4);
  state.panX = (w - state.imgW * state.zoom) / 2;
  state.panY = (h - state.imgH * state.zoom) / 2;
  updateZoomReadout();
  renderCanvas();
}

function setZoomAt(nextZoom, anchorX, anchorY) {
  const clamped = Math.max(0.1, Math.min(16, nextZoom));
  if (state.imgW && state.imgH) {
    const imgX = (anchorX - state.panX) / state.zoom;
    const imgY = (anchorY - state.panY) / state.zoom;
    state.zoom = clamped;
    state.panX = anchorX - imgX * state.zoom;
    state.panY = anchorY - imgY * state.zoom;
  } else {
    state.zoom = clamped;
  }
  updateZoomReadout();
  renderCanvas();
}

function setZoomCentered(nextZoom) {
  const rect = els.canvasStage.getBoundingClientRect();
  setZoomAt(nextZoom, rect.width / 2, rect.height / 2);
}

function updateZoomReadout() {
  els.zoomReadout.textContent = `${Math.round(state.zoom * 100)}%`;
}

function screenToImage(clientX, clientY) {
  const rect = els.canvas.getBoundingClientRect();
  const sx = clientX - rect.left;
  const sy = clientY - rect.top;
  if (!state.imgW || !state.imgH) return null;
  const ix = (sx - state.panX) / state.zoom;
  const iy = (sy - state.panY) / state.zoom;
  return { sx, sy, ix, iy, inside: ix >= 0 && iy >= 0 && ix < state.imgW && iy < state.imgH };
}

function findHitPoint(sx, sy) {
  const curPts = getNormalizedPoints().filter((p) => {
    if (p.frame !== state.currentFrame) return false;
    if (state.filterActiveObj && p.object_id !== state.activeObjectId) return false;
    return true;
  });
  let best = null;
  let bestDist = 14;
  for (const p of curPts) {
    const px = state.panX + p.x * state.zoom;
    const py = state.panY + p.y * state.zoom;
    const d = Math.hypot(sx - px, sy - py);
    if (d < bestDist) {
      bestDist = d;
      best = p;
    }
  }
  return best;
}

function drawCheckerboard(x, y, w, h) {
  const cell = 12;
  ctx.save();
  ctx.beginPath();
  ctx.rect(x, y, w, h);
  ctx.clip();
  ctx.fillStyle = "#1c2028";
  ctx.fillRect(x, y, w, h);
  ctx.fillStyle = "#272c37";
  const cols = Math.ceil(w / cell);
  const rows = Math.ceil(h / cell);
  for (let r = 0; r < rows; r++) {
    for (let c = (r % 2); c < cols; c += 2) {
      ctx.fillRect(x + c * cell, y + r * cell, cell, cell);
    }
  }
  ctx.restore();
}

function renderCanvas() {
  const { w, h, dpr } = resizeCanvasToStage();
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, w, h);

  if (!state.img || !state.imgW || !state.imgH) return;

  const drawX = state.panX;
  const drawY = state.panY;
  const drawW = state.imgW * state.zoom;
  const drawH = state.imgH * state.zoom;

  // Frame shadow + subtle border
  ctx.save();
  ctx.shadowColor = "rgba(0,0,0,0.55)";
  ctx.shadowBlur = 18;
  ctx.fillStyle = "#000";
  ctx.fillRect(drawX, drawY, drawW, drawH);
  ctx.restore();

  const view = inferViewParam();
  if (view === "seg_cutout" || view === "matting_cutout") {
    drawCheckerboard(drawX, drawY, drawW, drawH);
  }

  ctx.imageSmoothingEnabled = state.zoom < 2.2;
  ctx.drawImage(state.img, drawX, drawY, drawW, drawH);

  ctx.strokeStyle = "rgba(255,255,255,0.12)";
  ctx.lineWidth = 1;
  ctx.strokeRect(drawX + 0.5, drawY + 0.5, drawW - 1, drawH - 1);

  // Draw numbered prompt point markers for current frame
  const curPts = getNormalizedPoints().filter((p) => {
    if (p.frame !== state.currentFrame) return false;
    if (state.filterActiveObj && p.object_id !== state.activeObjectId) return false;
    return true;
  });

  curPts.forEach((p, idx) => {
    const isActiveObj = p.object_id === state.activeObjectId;
    const isHovered = state.hoverPoint && state.hoverPoint.x === p.x && state.hoverPoint.y === p.y && state.hoverPoint.object_id === p.object_id;
    const px = state.panX + p.x * state.zoom;
    const py = state.panY + p.y * state.zoom;
    const radius = isActiveObj ? (isHovered ? 9 : 7.5) : 6;
    const objColor = getObjectColor(p.object_id);

    ctx.save();
    ctx.globalAlpha = isActiveObj ? 1.0 : 0.48;

    // Outer object color ring when hovered or inactive for clarity
    if (isHovered) {
      ctx.beginPath();
      ctx.arc(px, py, radius + 4, 0, Math.PI * 2);
      ctx.strokeStyle = "#fff";
      ctx.lineWidth = 1.6;
      ctx.stroke();
    }

    // Dark shadow halo
    ctx.beginPath();
    ctx.arc(px, py, radius + 1.5, 0, Math.PI * 2);
    ctx.fillStyle = "rgba(0,0,0,0.72)";
    ctx.fill();

    // Main circle (+ green / - red)
    ctx.beginPath();
    ctx.arc(px, py, radius, 0, Math.PI * 2);
    ctx.fillStyle = p.positive ? "#16a34a" : "#dc2626";
    ctx.fill();
    ctx.lineWidth = isActiveObj ? 1.6 : 1.1;
    ctx.strokeStyle = isActiveObj ? "#ffffff" : objColor;
    ctx.stroke();

    // + / - sign
    ctx.strokeStyle = "#ffffff";
    ctx.lineWidth = 1.8;
    ctx.lineCap = "round";
    ctx.beginPath();
    ctx.moveTo(px - 3.2, py);
    ctx.lineTo(px + 3.2, py);
    if (p.positive) {
      ctx.moveTo(px, py - 3.2);
      ctx.lineTo(px, py + 3.2);
    }
    ctx.stroke();

    // Number index badge
    const badgeText = `${idx + 1}`;
    ctx.font = "600 9.5px Cascadia Mono, Consolas, ui-monospace, monospace";
    const tw = Math.max(11, ctx.measureText(badgeText).width + 5);
    const bx = px + radius + 1;
    const by = py - radius - 4;
    ctx.fillStyle = objColor;
    ctx.fillRect(bx, by, tw, 12);
    ctx.strokeStyle = "rgba(0,0,0,0.7)";
    ctx.lineWidth = 1;
    ctx.strokeRect(bx, by, tw, 12);
    ctx.fillStyle = "#ffffff";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(badgeText, bx + tw / 2, by + 6.5);

    ctx.restore();
  });

  // Hover reticle
  if (state.hoverImgPos && state.hoverImgPos.inside && !state.isPanning) {
    const sx = state.panX + state.hoverImgPos.ix * state.zoom;
    const sy = state.panY + state.hoverImgPos.iy * state.zoom;
    ctx.save();
    ctx.strokeStyle = "rgba(255,255,255,0.28)";
    ctx.lineWidth = 1;
    ctx.setLineDash([3, 3]);
    ctx.beginPath();
    ctx.moveTo(sx, drawY);
    ctx.lineTo(sx, drawY + drawH);
    ctx.moveTo(drawX, sy);
    ctx.lineTo(drawX + drawW, sy);
    ctx.stroke();
    ctx.restore();
  }
}

// ---------- Navigation & Playback ----------

function goToFrame(frame) {
  const next = clampFrame(frame);
  if (next === state.currentFrame && state.img) return;
  state.currentFrame = next;
  renderTimeline();
  renderCanvas();
  requestFrame(next);
}

function stopPlayback() {
  state.playing = false;
  if (state.playTimer) {
    window.clearTimeout(state.playTimer);
    state.playTimer = null;
  }
  renderTimeline();
}

function startPlayback() {
  if (getTotalFrames() <= 1) return;
  state.playing = true;
  renderTimeline();
  const fps = Math.max(1, Math.min(60, Number(state.session?.source?.fps || 24)));
  const interval = 1000 / fps;

  const tick = async () => {
    if (!state.playing) return;
    const t0 = performance.now();
    const inPt = Math.max(0, Number(state.session?.in_point ?? 0));
    const outPt = Math.min(getMaxFrame(), Number(state.session?.out_point ?? getMaxFrame()));
    let next = state.currentFrame + 1;
    if (next > outPt) next = inPt;
    state.currentFrame = next;
    renderTimeline();
    await requestFrame(next);
    if (!state.playing) return;
    const elapsed = performance.now() - t0;
    state.playTimer = window.setTimeout(tick, Math.max(16, interval - elapsed));
  };
  tick();
}

function togglePlayback() {
  if (state.playing) stopPlayback();
  else startPlayback();
}

// ---------- Actions ----------

async function saveSettings(partial, silent = true) {
  if (!state.sessionId) return;
  try {
    const resp = await apiRequest("/api/session/settings", {
      method: "POST",
      body: { session_id: state.sessionId, ...partial },
    });
    if (resp?.session) {
      state.session = resp.session;
      renderSessionUI();
      renderTimeline();
      updateModelBadges();
    }
    if (!silent) showToast(t("toastRefreshed"), "ok");
  } catch (err) {
    if (!silent) showToast(err?.message || "Failed to save settings", "err");
  }
}

function scheduleSettingsSave(partial) {
  state.pendingSettings = { ...state.pendingSettings, ...partial };
  if (state.settingsDebounce) window.clearTimeout(state.settingsDebounce);
  state.settingsDebounce = window.setTimeout(() => {
    const batch = state.pendingSettings;
    state.pendingSettings = {};
    state.settingsDebounce = null;
    saveSettings(batch, true);
  }, 260);
}

async function selectObject(id) {
  state.activeObjectId = Math.max(0, Math.min(7, id));
  renderObjectsBar();
  renderCanvas();
  if (state.filterActiveObj) {
    requestFrame(state.currentFrame);
  }
  await saveSettings({ active_object_id: state.activeObjectId }, true);
}

async function promptRenameObject(id) {
  const curName = getObjectName(id);
  const next = window.prompt(t("renameObjectPrompt", { id }), curName);
  if (next === null || !next.trim() || next.trim() === curName) return;
  try {
    const resp = await apiRequest("/api/session/objects/rename", {
      method: "POST",
      body: { session_id: state.sessionId, object_id: id, name: next.trim() },
    });
    if (state.session) {
      state.session.objects = resp.objects || state.session.objects;
      if (resp.revision !== undefined) state.session.revision = resp.revision;
    }
    renderSessionUI();
    renderObjectsBar();
    renderExportObjects();
  } catch (err) {
    showToast(err?.message || "Rename failed", "err");
  }
}

async function addPoint(ix, iy, positive) {
  if (!state.sessionId || !state.session?.status?.loaded) return;
  const x = Math.max(0, Math.min(state.imgW - 1, Math.round(ix)));
  const y = Math.max(0, Math.min(state.imgH - 1, Math.round(iy)));
  const samModel = els.selectSamModel.value || "Base";

  const resp = await executeWithGates(
    () =>
      apiRequest("/api/session/points/add", {
        method: "POST",
        body: {
          session_id: state.sessionId,
          frame: state.currentFrame,
          object_id: state.activeObjectId,
          positive,
          x,
          y,
          auto_download: false,
        },
      }),
    { modelKeys: [samModel] }
  );

  if (!resp) return;
  state.points = resp.points || state.points;
  if (state.session) {
    if (resp.objects) state.session.objects = resp.objects;
    if (resp.revision !== undefined) state.session.revision = resp.revision;
  }
  renderSessionUI();
  renderObjectsBar();
  renderTimeline();
  renderCanvas();
  requestFrame(state.currentFrame);
  showToast(
    t("toastPointAdded", {
      type: positive ? t("toastPointPositive") : t("toastPointNegative"),
      obj: state.activeObjectId + 1,
    }),
    "ok",
    1600
  );
}

async function removePoint(pt) {
  if (!state.sessionId) return;
  try {
    const resp = await apiRequest("/api/session/points/remove", {
      method: "POST",
      body: {
        session_id: state.sessionId,
        frame: pt.frame,
        object_id: pt.object_id,
        x: pt.x,
        y: pt.y,
      },
    });
    state.points = resp.points || [];
    if (state.session) {
      if (resp.objects) state.session.objects = resp.objects;
      if (resp.revision !== undefined) state.session.revision = resp.revision;
    }
    renderSessionUI();
    renderObjectsBar();
    renderTimeline();
    renderCanvas();
    requestFrame(state.currentFrame);
    showToast(t("toastPointRemoved"), "info", 1500);
  } catch (err) {
    showToast(err?.message || "Remove point failed", "err");
  }
}

async function undoPoint() {
  if (!state.sessionId) return;
  try {
    const resp = await apiRequest("/api/session/points/undo", {
      method: "POST",
      body: { session_id: state.sessionId },
    });
    if (!resp.removed) {
      showToast(t("toastNoPointsToUndo"), "info", 1800);
      return;
    }
    state.points = resp.points || [];
    if (state.session) {
      if (resp.objects) state.session.objects = resp.objects;
      if (resp.revision !== undefined) state.session.revision = resp.revision;
    }
    renderSessionUI();
    renderObjectsBar();
    renderTimeline();
    renderCanvas();
    requestFrame(state.currentFrame);
    showToast(t("toastPointUndone"), "info", 1600);
  } catch (err) {
    showToast(err?.message || "Undo failed", "err");
  }
}

async function clearPoints(scope) {
  els.clearDropdown.classList.add("hidden");
  if (!state.sessionId) return;
  try {
    const resp = await apiRequest("/api/session/points/clear", {
      method: "POST",
      body: {
        session_id: state.sessionId,
        scope,
        frame: state.currentFrame,
        object_id: state.activeObjectId,
      },
    });
    state.points = resp.points || [];
    if (state.session) {
      if (resp.objects) state.session.objects = resp.objects;
      if (resp.revision !== undefined) state.session.revision = resp.revision;
    }
    renderSessionUI();
    renderObjectsBar();
    renderTimeline();
    renderCanvas();
    requestFrame(state.currentFrame);
    showToast(t("toastPointsCleared"), "info", 1600);
  } catch (err) {
    showToast(err?.message || "Clear points failed", "err");
  }
}

async function browseClipAndLoad() {
  try {
    const resp = await apiRequest("/api/session/browse_file", {
      method: "POST",
      body: { mode: "file", title: t("browseClipBtn") },
    });
    if (resp?.cancelled || !resp?.path) return;
    els.inputSourcePath.value = resp.path;
    await loadClipPath(resp.path);
  } catch (err) {
    showToast(err?.message || "Browse failed", "err");
  }
}

async function loadClipPath(sourcePath) {
  const path = String(sourcePath || "").trim();
  if (!path || !state.sessionId) return;
  if (isLoadingClip()) return;

  state.isStartingLoad = true;
  state.loadingClipPath = path;
  state.loadPreviewShown = false;
  state.loadPreviewInFlight = false;
  updateLoadOverlayUI();

  try {
    const resp = await apiRequest("/api/session/load", {
      method: "POST",
      body: {
        session_id: state.sessionId,
        source_path: path,
        use_layer_trim: Boolean(els.chkUseTrim.checked),
        start_frame: null,
        end_frame: null,
        force_reload: Boolean(els.chkForceReload.checked),
      },
    });
    if (resp?.job) {
      state.isStartingLoad = false;
      await trackJob(resp.job);
    } else {
      state.isStartingLoad = false;
      state.loadingClipPath = "";
      updateLoadOverlayUI();
    }
  } catch (err) {
    state.isStartingLoad = false;
    state.loadingClipPath = "";
    updateLoadOverlayUI();
    showToast(err?.message || "Load clip failed", "err");
  }
}

async function applyWorkRange() {
  const maxF = getMaxFrame();
  const inPt = Math.max(0, Math.min(maxF, Math.round(Number(els.inputInPoint.value) || 0)));
  const outPt = Math.max(inPt, Math.min(maxF, Math.round(Number(els.inputOutPoint.value) || maxF)));
  els.inputInPoint.value = String(inPt);
  els.inputOutPoint.value = String(outPt);
  await saveSettings({ in_point: inPt, out_point: outPt }, true);
  showToast(t("toastRangeUpdated", { inPt, outPt }), "ok", 2000);
}

async function runTrack(direction) {
  if (!state.sessionId || !state.session?.status?.loaded) return;
  if (!state.points.length) {
    showToast(t("trackNeedPoints"), "warn", 3200);
    return;
  }
  const samModel = els.selectSamModel.value || "Base";
  const resp = await executeWithGates(
    () =>
      apiRequest("/api/session/track", {
        method: "POST",
        body: {
          session_id: state.sessionId,
          direction,
          current_frame: state.currentFrame,
          sam_model: samModel,
        },
      }),
    { modelKeys: [samModel] }
  );
  if (resp?.job) await trackJob(resp.job);
}

async function clearTracking() {
  if (!state.sessionId) return;
  try {
    const resp = await apiRequest("/api/session/tracking/clear", {
      method: "POST",
      body: { session_id: state.sessionId, keep_points: true },
    });
    if (resp?.session) state.session = resp.session;
    renderSessionUI();
    requestFrame(state.currentFrame);
    showToast(t("toastTrackingCleared"), "info");
  } catch (err) {
    showToast(err?.message || "Clear tracking failed", "err");
  }
}

async function runDedupe() {
  if (!state.sessionId) return;
  try {
    const resp = await apiRequest("/api/session/dedupe", {
      method: "POST",
      body: { session_id: state.sessionId, sensitivity: Number(els.rangeDedupeSens.value) || 1.0 },
    });
    if (resp?.job) await trackJob(resp.job);
  } catch (err) {
    showToast(err?.message || "Dedupe failed", "err");
  }
}

async function undoDedupe() {
  if (!state.sessionId) return;
  try {
    const resp = await apiRequest("/api/session/dedupe/undo", {
      method: "POST",
      body: { session_id: state.sessionId },
    });
    if (resp?.session) state.session = resp.session;
    renderSessionUI();
    requestFrame(state.currentFrame);
  } catch (err) {
    showToast(err?.message || "Undo dedupe failed", "err");
  }
}

async function applyCleanup() {
  if (!state.sessionId) return;
  if (state.settingsDebounce) {
    window.clearTimeout(state.settingsDebounce);
    state.settingsDebounce = null;
  }
  const extra = state.pendingSettings;
  state.pendingSettings = {};
  await saveSettings(
    {
      ...extra,
      holes: Number(els.rangeHoles.value) || 0,
      dots: Number(els.rangeDots.value) || 0,
      border_fix: Number(els.rangeBorderFix.value) || 0,
      grow: Number(els.rangeGrow.value) || 0,
      antialias: Boolean(els.chkAntialias.checked),
      matany_grow: Number(els.rangeMatanyGrow.value) || 0,
      matany_gamma: Number(els.rangeMatanyGamma.value) || 1.0,
    },
    true
  );
  try {
    const resp = await apiRequest("/api/session/cleanup/apply", {
      method: "POST",
      body: { session_id: state.sessionId },
    });
    if (resp?.job) await trackJob(resp.job);
  } catch (err) {
    showToast(err?.message || "Apply cleanup failed", "err");
  }
}

async function runMatting() {
  if (!state.sessionId || !state.session?.status?.loaded) return;
  const model = els.selectMattingModel.value || "MatAnyone2";
  const modelKeys = ACTION_MODELS[model] || [];
  const resp = await executeWithGates(
    ({ acceptNc }) =>
      apiRequest("/api/session/matting", {
        method: "POST",
        body: {
          session_id: state.sessionId,
          matting_model: model,
          combined: Boolean(els.chkMatanyCombined.checked),
          res: Number(els.selectMatanyRes.value) || 1080,
          overlap: Number(els.inputMatanyOverlap.value) || 2,
          chunk: Number(els.rangeMatanyChunk.value) || 16,
          accept_nc_license: acceptNc,
        },
      }),
    { modelKeys }
  );
  if (resp?.job) await trackJob(resp.job);
}

async function clearMatting() {
  if (!state.sessionId) return;
  try {
    const resp = await apiRequest("/api/session/matting/clear", {
      method: "POST",
      body: { session_id: state.sessionId },
    });
    if (resp?.session) state.session = resp.session;
    renderSessionUI();
    requestFrame(state.currentFrame);
    showToast(t("toastMattingCleared"), "info");
  } catch (err) {
    showToast(err?.message || "Clear matting failed", "err");
  }
}

async function runRemoval() {
  if (!state.sessionId || !state.session?.status?.loaded) return;
  const method = els.selectRemovalMethod.value || "MiniMax-Remover";
  const modelKeys = ACTION_MODELS[method] || [];
  const resp = await executeWithGates(
    ({ acceptNc }) =>
      apiRequest("/api/session/removal", {
        method: "POST",
        body: {
          session_id: state.sessionId,
          removal_method: method,
          inpaint_grow: Number(els.rangeInpaintGrow.value) || 5,
          minimax_steps: Number(els.rangeMinimaxSteps.value) || 6,
          minimax_resolution: Number(els.selectMinimaxRes.value) || 480,
          minimax_vae_tiling: Boolean(els.chkMinimaxTiling.checked),
          propainterx_resolution: Number(els.selectPropainterxRes.value) || 480,
          accept_nc_license: acceptNc,
        },
      }),
    { modelKeys }
  );
  if (resp?.job) await trackJob(resp.job);
}

async function clearRemoval() {
  if (!state.sessionId) return;
  try {
    const resp = await apiRequest("/api/session/removal/clear", {
      method: "POST",
      body: { session_id: state.sessionId },
    });
    if (resp?.session) state.session = resp.session;
    renderSessionUI();
    requestFrame(state.currentFrame);
    showToast(t("toastRemovalCleared"), "info");
  } catch (err) {
    showToast(err?.message || "Clear removal failed", "err");
  }
}

async function browseExportDir() {
  try {
    const resp = await apiRequest("/api/session/browse_file", {
      method: "POST",
      body: { mode: "folder", title: t("exportDirLabel") },
    });
    if (resp?.cancelled || !resp?.path) return;
    els.inputExportDir.value = resp.path;
  } catch (err) {
    showToast(err?.message || "Browse folder failed", "err");
  }
}

async function applyAndReturnToBae() {
  if (!state.sessionId) {
    showToast(t("errNoSession"), "warn");
    return;
  }
  els.btnApplyReturn.disabled = true;
  try {
    const resp = await apiRequest("/api/session/apply_and_return", {
      method: "POST",
      body: { session_id: state.sessionId },
    });
    if (state.session && resp?.revision !== undefined) {
      state.session.revision = resp.revision;
    }
    if (resp?.storage_mode) state.storageInfo.storage_mode = resp.storage_mode === "project" ? "project" : "temp";
    if (resp?.storage_dir) state.storageInfo.storage_dir = resp.storage_dir;
    renderSessionUI();

    const hasOutputs = Boolean(
      state.session?.status?.has_masks ||
      state.session?.status?.has_matting ||
      state.session?.status?.has_removal
    );
    const msg = !hasOutputs
      ? t("applyReturnNoOutput")
      : resp?.focused_host
        ? t("applyReturnSyncedFocus")
        : t("applyReturnSyncedManual");
    showToast(msg, hasOutputs ? "ok" : "info", 4200);

    if (hasOutputs) {
      window.setTimeout(() => {
        try {
          window.close();
        } catch (_) {
          // ignore if browser blocks closing non-popup tab
        }
        els.btnApplyReturn.disabled = false;
      }, 350);
    } else {
      els.btnApplyReturn.disabled = false;
    }
  } catch (err) {
    els.btnApplyReturn.disabled = false;
    showToast(err?.message || "Sync failed", "err");
  }
}

async function runExport() {
  if (!state.sessionId) return;
  const outputDir = String(els.inputExportDir.value || "").trim();
  if (!outputDir) {
    showToast(t("exportDirRequired"), "warn");
    return;
  }
  try {
    const resp = await apiRequest("/api/session/export", {
      method: "POST",
      body: {
        session_id: state.sessionId,
        output_dir: outputDir,
        output_type: els.selectExportType.value,
        format: els.selectExportFormat.value,
        object_id: Number(els.selectExportObject.value),
        filename_prefix: String(els.inputExportPrefix.value || "").trim(),
      },
    });
    if (resp?.job) await trackJob(resp.job);
  } catch (err) {
    showToast(err?.message || "Export failed", "err");
  }
}

async function setupSammieRuntime() {
  try {
    const resp = await apiRequest("/api/models/setup_sammie", {
      method: "POST",
      body: {},
    });
    if (resp?.job) await trackJob(resp.job);
  } catch (err) {
    if (err instanceof ApiError && (err.status === 404 || err.status === 405)) {
      showToast(t("runtimeSetupUnavailable"), "warn", 6500);
    } else {
      showToast(err?.message || "Setup failed", "err", 5000);
    }
  }
}

// ---------- Models & Licenses Modal ----------

function renderModelsModal() {
  els.modelsDirPath.textContent = state.modelsDir || "—";
  els.modelsDirPath.title = state.modelsDir || "";
  clearEl(els.modelsCatalogBody);

  const groups = [
    { key: "segmentation", label: t("modelsGroupSeg") },
    { key: "matting", label: t("modelsGroupMatting") },
    { key: "removal", label: t("modelsGroupRemoval") },
  ];

  for (const g of groups) {
    const list = state.modelsCatalog.filter((m) => m.group === g.key);
    if (!list.length) continue;

    els.modelsCatalogBody.appendChild(el("div", { className: "model-group-title", textContent: g.label }));
    const container = el("div", { className: "model-list" });

    for (const m of list) {
      const sizeBytes = m.downloaded && m.disk_bytes ? m.disk_bytes : m.size_bytes;
      const isNc = Boolean(m.non_commercial);
      const rawLic = String(m.license || m.license_id || (isNc ? t("badgeNC") : t("badgeOpen")));
      const shortLic = rawLic
        .replace(/\s*\((?:Non-Commercial|NC)\)\s*$/i, "")
        .replace(/\s*Community\s*$/i, "")
        .trim();
      const licTooltip = [rawLic, i18n.licenseDescription(m.license_id)].filter(Boolean).join(" — ");
      const licTags = [
        el("span", {
          className: `tag ${isNc ? "tag-nc" : "tag-open"}`,
          textContent: shortLic || m.license_id || t("badgeOpen"),
          title: licTooltip,
        }),
      ];
      if (isNc) {
        licTags.push(
          el("span", {
            className: "tag tag-nc",
            textContent: t("badgeNCShort"),
            title: licTooltip,
          })
        );
      }
      if (isNc && (m.nc_accepted || state.acceptedNcLicenses[m.license_id])) {
        licTags.push(el("span", { className: "tag tag-ok", textContent: t("badgeAccepted") }));
      }

      const actions = [];
      if (m.url && /^https?:\/\//i.test(m.url)) {
        actions.push(
          el("a", {
            className: "model-link",
            href: m.url,
            target: "_blank",
            rel: "noopener noreferrer",
            textContent: t("modelLinkBtn"),
          })
        );
      }
      if (m.downloaded) {
        actions.push(
          el("button", {
            type: "button",
            className: "btn btn-xs btn-danger",
            textContent: t("modelDeleteBtn"),
            onclick: () => deleteModel(m),
          })
        );
      } else {
        actions.push(
          el("button", {
            type: "button",
            className: "btn btn-xs btn-primary",
            textContent: t("modelDownloadBtn"),
            onclick: () => downloadModelFromModal(m),
          })
        );
      }

      container.appendChild(
        el("div", { className: "model-row" }, [
          el("div", { className: "model-main" }, [
            el("div", { className: "model-name" }, [
              el("span", {
                className: `status-dot`,
                style: `background:${m.downloaded ? "var(--teal)" : "var(--text-muted)"}`,
              }),
              el("span", { className: "model-name-text", textContent: m.display_name || m.key, title: m.display_name || m.key }),
              el("span", {
                className: "mono",
                style: "font-size:10px;color:var(--text-muted)",
                textContent: m.key,
              }),
            ]),
            el("div", { className: "model-file", textContent: m.rel_path || m.filename || "", title: m.rel_path || "" }),
          ]),
          el("div", { className: "model-size", textContent: formatBytes(sizeBytes) }),
          el("div", { className: "model-lic" }, licTags),
          el("div", { className: "model-actions" }, actions),
        ])
      );
    }

    els.modelsCatalogBody.appendChild(container);
  }
}

async function openModelsModal() {
  els.modalModels.classList.remove("hidden");
  renderModelsModal();
  await refreshModels();
}

async function downloadModelFromModal(m) {
  const resp = await executeWithGates(
    ({ acceptNc }) =>
      apiRequest("/api/models/download", {
        method: "POST",
        body: { keys: [m.key], accept_nc_license: acceptNc },
      }),
    { modelKeys: [m.key] }
  );
  if (resp?.job) await trackJob(resp.job);
}

async function deleteModel(m) {
  if (!window.confirm(t("modelDeleteConfirm", { name: m.display_name || m.key }))) return;
  try {
    await apiRequest("/api/models/delete", {
      method: "POST",
      body: { key: m.key },
    });
    showToast(t("toastModelDeleted", { key: m.key }), "ok");
    await refreshModels();
  } catch (err) {
    showToast(err?.message || "Delete model failed", "err");
  }
}

// ---------- Sessions Popover ----------

async function toggleSessionsPopover() {
  if (!els.sessionsPopover.classList.contains("hidden")) {
    els.sessionsPopover.classList.add("hidden");
    return;
  }
  if (!state.token) return;

  const pillRect = els.sessionPill.getBoundingClientRect();
  els.sessionsPopover.style.left = `${Math.max(8, Math.min(window.innerWidth - 332, pillRect.left))}px`;
  els.sessionsPopover.style.top = `${pillRect.bottom + 6}px`;
  els.sessionsPopover.classList.remove("hidden");
  clearEl(els.sessionsPopover);

  try {
    const data = await apiRequest("/api/sessions");
    const sessions = data?.sessions || [];
    els.sessionsPopover.appendChild(
      el("div", { className: "session-pop-title" }, [
        el("span", { textContent: t("sessionsMenuTitle") }),
        el("button", {
          type: "button",
          className: "btn btn-xs btn-ghost",
          textContent: t("copyIdBtn"),
          onclick: async () => {
            if (state.sessionId && (await safeCopy(state.sessionId))) {
              showToast(t("copiedSession", { id: state.sessionId }), "ok", 1800);
            }
          },
        }),
      ])
    );

    if (!sessions.length) {
      els.sessionsPopover.appendChild(
        el("div", { style: "padding:10px;color:var(--text-muted);text-align:center", textContent: t("toastSessionsEmpty") })
      );
      return;
    }

    for (const item of sessions) {
      const active = item.session_id === state.sessionId;
      els.sessionsPopover.appendChild(
        el(
          "button",
          {
            type: "button",
            className: `session-item ${active ? "active" : ""}`,
            onclick: async () => {
              els.sessionsPopover.classList.add("hidden");
              state.sessionId = item.session_id;
              state.hasFittedOnce = false;
              state.loadPreviewShown = false;
              state.loadPreviewInFlight = false;
              state.loadingClipPath = "";
              state.currentFrame = 0;
              await attachOrDiscoverSession();
              if (getTotalFrames() > 0) {
                requestFrame(0);
              } else {
                await maybeAutoLoadHostSource();
              }
            },
          },
          [
            el("div", { className: "session-item-id" }, [
              el("span", { textContent: item.session_id }),
              el("span", { style: "color:var(--teal)", textContent: `r${item.revision ?? 0} · ${t("sessionsFrames", { n: item.total_frames ?? 0 })}` }),
            ]),
            el("div", { className: "session-item-path", textContent: item.source_path || t("clipNotLoaded"), title: item.source_path || "" }),
          ]
        )
      );
    }
  } catch (err) {
    els.sessionsPopover.classList.add("hidden");
  }
}

// ---------- UI Sync & I18N ----------

function syncViewTabs() {
  for (const btn of els.viewTabs) {
    btn.classList.toggle("active", !state.bgPreview && btn.dataset.view === state.viewMode);
  }
  els.btnToggleMasks.classList.toggle("active", state.showMasks);
  els.btnToggleOutlines.classList.toggle("active", state.showOutlines);
  els.btnToggleBg.classList.toggle("active", state.bgPreview);
}

function syncRemovalParamVisibility() {
  const isPro = els.selectRemovalMethod.value === "ProPainterX";
  els.minimaxParams.classList.toggle("hidden", isPro);
  els.propainterxParams.classList.toggle("hidden", !isPro);
}

function switchTab(tab) {
  state.activeTab = tab;
  for (const b of els.inspTabs) b.classList.toggle("active", b.dataset.tab === tab);
  for (const p of els.inspPanes) p.classList.toggle("hidden", p.dataset.pane !== tab);
}

function applyStaticI18n() {
  document.title = `${t("appTitle")} — ${t("appSubtitle")}`;
  els.btnApplyReturn.title = t("applyReturnTooltip");
  els.btnLang.textContent = t("langToggle");
  els.btnLang.title = t("langTooltip");
  els.btnRefresh.title = t("refreshTooltip");
  els.btnPrevFrame.title = t("prevFrameTooltip");
  els.btnNextFrame.title = t("nextFrameTooltip");
  els.btnPlay.title = state.playing ? t("pauseTooltip") : t("playTooltip");
  els.btnSetIn.title = t("setInTooltip");
  els.btnSetOut.title = t("setOutTooltip");
  els.btnUndoPoint.title = t("undoPointTooltip");
  els.btnClearFrame.title = t("clearFrameTooltip");
  els.btnZoomIn.title = t("zoomInTooltip");
  els.btnZoomOut.title = t("zoomOutTooltip");
  els.btnZoomFit.title = t("zoomFitTooltip");
  els.btnRenameObj.title = t("renameObjectTooltip");
  els.inputSourcePath.placeholder = t("manualPathPlaceholder");
  els.inputExportDir.placeholder = t("exportDirPlaceholder");

  for (const node of document.querySelectorAll("[data-i18n]")) {
    const key = node.getAttribute("data-i18n");
    node.textContent = t(key);
  }

  // Shortcut grid
  clearEl(els.shortcutGrid);
  const shortcuts = t("shortcutList");
  if (Array.isArray(shortcuts)) {
    for (const [k, desc] of shortcuts) {
      els.shortcutGrid.appendChild(el("span", { className: "kbd", textContent: k }));
      els.shortcutGrid.appendChild(el("span", { className: "shortcut-desc", textContent: desc }));
    }
  }

  renderHealthUI();
  renderSessionUI();
  renderObjectsBar();
  renderExportObjects();
  renderTimeline();
  updateModelBadges();
  if (!els.modalModels.classList.contains("hidden")) renderModelsModal();
}

// ---------- Event Bindings ----------

function bindEvents() {
  // Top bar
  els.btnLang.addEventListener("click", () => {
    i18n.toggleLang();
    applyStaticI18n();
  });
  els.btnRefresh.addEventListener("click", async () => {
    await Promise.all([refreshHealth(), refreshModels(), refreshSessionState()]);
    requestFrame(state.currentFrame);
    showToast(t("toastRefreshed"), "info", 1400);
  });
  els.btnApplyReturn.addEventListener("click", applyAndReturnToBae);
  els.btnModels.addEventListener("click", openModelsModal);
  els.sessionPill.addEventListener("click", toggleSessionsPopover);

  // Runtime banner
  els.btnSetupRuntime.addEventListener("click", setupSammieRuntime);
  els.btnRecheckRuntime.addEventListener("click", refreshHealth);

  // View tabs & toggles
  for (const btn of els.viewTabs) {
    btn.addEventListener("click", () => {
      state.bgPreview = false;
      state.viewMode = btn.dataset.view;
      syncViewTabs();
      requestFrame(state.currentFrame);
    });
  }
  els.btnToggleMasks.addEventListener("click", () => {
    state.showMasks = !state.showMasks;
    syncViewTabs();
    requestFrame(state.currentFrame);
  });
  els.btnToggleOutlines.addEventListener("click", () => {
    state.showOutlines = !state.showOutlines;
    syncViewTabs();
    requestFrame(state.currentFrame);
  });
  els.btnToggleBg.addEventListener("click", () => {
    state.bgPreview = !state.bgPreview;
    syncViewTabs();
    requestFrame(state.currentFrame);
  });
  els.inputBgColor.addEventListener("change", async () => {
    state.bgColorHex = els.inputBgColor.value;
    await saveSettings({ bgcolor: hexToRgb(state.bgColorHex) }, true);
    showToast(t("toastBgColorUpdated"), "ok", 1400);
    if (state.bgPreview) requestFrame(state.currentFrame);
  });

  // Zoom controls
  els.btnZoomOut.addEventListener("click", () => setZoomCentered(state.zoom / 1.25));
  els.btnZoomIn.addEventListener("click", () => setZoomCentered(state.zoom * 1.25));
  els.zoomReadout.addEventListener("click", () => setZoomCentered(1));
  els.btnZoomFit.addEventListener("click", fitCanvas);

  // Canvas interactions
  els.canvas.addEventListener("contextmenu", (e) => e.preventDefault());
  els.canvas.addEventListener("wheel", (e) => {
    e.preventDefault();
    const rect = els.canvas.getBoundingClientRect();
    const factor = e.deltaY < 0 ? 1.15 : 1 / 1.15;
    setZoomAt(state.zoom * factor, e.clientX - rect.left, e.clientY - rect.top);
  }, { passive: false });

  let mouseDownInfo = null;
  els.canvas.addEventListener("mousedown", (e) => {
    if (e.button === 1 || (e.button === 0 && state.spaceHeld)) {
      e.preventDefault();
      state.isPanning = true;
      state.spaceDragged = state.spaceHeld;
      state.panStartX = e.clientX;
      state.panStartY = e.clientY;
      state.panOriginX = state.panX;
      state.panOriginY = state.panY;
      els.canvasStage.classList.add("panning");
      return;
    }
    if (e.button === 0 || e.button === 2) {
      mouseDownInfo = { button: e.button, x: e.clientX, y: e.clientY, shiftKey: e.shiftKey, altKey: e.altKey };
    }
  });

  window.addEventListener("mousemove", (e) => {
    if (state.isPanning) {
      state.panX = state.panOriginX + (e.clientX - state.panStartX);
      state.panY = state.panOriginY + (e.clientY - state.panStartY);
      renderCanvas();
      return;
    }
    const coords = screenToImage(e.clientX, e.clientY);
    state.hoverImgPos = coords;
    if (coords && coords.inside) {
      els.hudCoords.textContent = `X: ${Math.floor(coords.ix)}  Y: ${Math.floor(coords.iy)}`;
      state.hoverPoint = findHitPoint(coords.sx, coords.sy);
    } else {
      els.hudCoords.textContent = "X: —  Y: —";
      state.hoverPoint = null;
    }
    if (state.img) renderCanvas();

    if (state.scrubbing) {
      scrubToClientX(e.clientX);
    }
  });

  window.addEventListener("mouseup", (e) => {
    if (state.isPanning) {
      state.isPanning = false;
      els.canvasStage.classList.remove("panning");
      mouseDownInfo = null;
      return;
    }
    if (state.scrubbing) {
      state.scrubbing = false;
    }
    if (mouseDownInfo && Math.hypot(e.clientX - mouseDownInfo.x, e.clientY - mouseDownInfo.y) < 5) {
      const coords = screenToImage(e.clientX, e.clientY);
      if (coords && coords.inside) {
        if ((mouseDownInfo.button === 2 && mouseDownInfo.shiftKey) || (mouseDownInfo.button === 0 && mouseDownInfo.altKey)) {
          const hit = findHitPoint(coords.sx, coords.sy);
          if (hit) removePoint(hit);
        } else if (mouseDownInfo.button === 0) {
          addPoint(coords.ix, coords.iy, true);
        } else if (mouseDownInfo.button === 2) {
          addPoint(coords.ix, coords.iy, false);
        }
      }
    }
    mouseDownInfo = null;
  });

  els.canvas.addEventListener("mouseleave", () => {
    state.hoverImgPos = null;
    state.hoverPoint = null;
    els.hudCoords.textContent = "X: —  Y: —";
    if (state.img) renderCanvas();
  });

  // Scrubber
  function scrubToClientX(clientX) {
    const rect = els.scrubberTrack.getBoundingClientRect();
    if (rect.width <= 0) return;
    const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    const target = Math.round(ratio * getMaxFrame());
    goToFrame(target);
  }
  els.scrubberWrap.addEventListener("mousedown", (e) => {
    if (e.button !== 0) return;
    stopPlayback();
    state.scrubbing = true;
    scrubToClientX(e.clientX);
  });

  // Transport
  els.btnPrevFrame.addEventListener("click", () => { stopPlayback(); goToFrame(state.currentFrame - 1); });
  els.btnNextFrame.addEventListener("click", () => { stopPlayback(); goToFrame(state.currentFrame + 1); });
  els.btnPlay.addEventListener("click", togglePlayback);
  els.inputFrame.addEventListener("change", () => {
    stopPlayback();
    goToFrame(els.inputFrame.value);
  });
  els.btnSetIn.addEventListener("click", async () => {
    els.inputInPoint.value = String(state.currentFrame);
    await applyWorkRange();
  });
  els.btnSetOut.addEventListener("click", async () => {
    els.inputOutPoint.value = String(state.currentFrame);
    await applyWorkRange();
  });
  els.btnUndoPoint.addEventListener("click", undoPoint);
  els.btnClearFrame.addEventListener("click", () => clearPoints("frame"));
  els.btnClearMenu.addEventListener("click", (e) => {
    e.stopPropagation();
    els.clearDropdown.classList.toggle("hidden");
  });
  for (const item of els.clearDropdown.querySelectorAll("[data-clear-scope]")) {
    item.addEventListener("click", () => clearPoints(item.dataset.clearScope));
  }

  // Inspector tabs
  for (const b of els.inspTabs) {
    b.addEventListener("click", () => switchTab(b.dataset.tab));
  }

  // Object actions
  els.btnFilterObj.addEventListener("click", () => {
    state.filterActiveObj = !state.filterActiveObj;
    renderObjectsBar();
    renderCanvas();
    requestFrame(state.currentFrame);
  });
  els.btnRenameObj.addEventListener("click", () => promptRenameObject(state.activeObjectId));

  // Clip
  els.btnEmptyBrowse.addEventListener("click", browseClipAndLoad);
  els.btnBrowseClip.addEventListener("click", browseClipAndLoad);
  els.btnLoadClip.addEventListener("click", () => loadClipPath(els.inputSourcePath.value));
  els.inputSourcePath.addEventListener("keydown", (e) => {
    if (e.key === "Enter") loadClipPath(els.inputSourcePath.value);
  });
  els.btnApplyRange.addEventListener("click", applyWorkRange);

  // Track
  els.selectSamModel.addEventListener("change", () => {
    updateModelBadges();
    saveSettings({ sam_model: els.selectSamModel.value }, true);
  });
  els.btnPropagate.addEventListener("click", () => runTrack("full"));
  els.btnTrackBack.addEventListener("click", () => runTrack("backward"));
  els.btnStepBack.addEventListener("click", () => runTrack("step_backward"));
  els.btnStepFwd.addEventListener("click", () => runTrack("step_forward"));
  els.btnTrackFwd.addEventListener("click", () => runTrack("forward"));
  els.btnClearTracking.addEventListener("click", clearTracking);

  els.rangeDedupeSens.addEventListener("input", () => {
    els.valDedupeSens.textContent = Number(els.rangeDedupeSens.value).toFixed(1);
  });
  els.btnDedupe.addEventListener("click", runDedupe);
  els.btnDedupeUndo.addEventListener("click", undoDedupe);

  const bindRangePair = (input, label, fmt, key) => {
    input.addEventListener("input", () => {
      label.textContent = fmt(input.value);
      scheduleSettingsSave({ [key]: Number(input.value) });
    });
  };
  bindRangePair(els.rangeHoles, els.valHoles, (v) => String(v), "holes");
  bindRangePair(els.rangeDots, els.valDots, (v) => String(v), "dots");
  bindRangePair(els.rangeBorderFix, els.valBorderFix, (v) => String(v), "border_fix");
  bindRangePair(els.rangeGrow, els.valGrow, (v) => String(v), "grow");
  els.chkAntialias.addEventListener("change", () => saveSettings({ antialias: els.chkAntialias.checked }, true));
  els.btnApplyCleanup.addEventListener("click", applyCleanup);

  // Matte
  els.selectMattingModel.addEventListener("change", () => {
    updateModelBadges();
    saveSettings({ matting_model: els.selectMattingModel.value }, true);
  });
  els.selectMatanyRes.addEventListener("change", () => saveSettings({ matany_res: Number(els.selectMatanyRes.value) }, true));
  els.inputMatanyOverlap.addEventListener("change", () => saveSettings({ matany_overlap: Number(els.inputMatanyOverlap.value) || 0 }, true));
  bindRangePair(els.rangeMatanyChunk, els.valMatanyChunk, (v) => String(v), "matany_chunk");
  els.chkMatanyCombined.addEventListener("change", () => saveSettings({ matany_combined: els.chkMatanyCombined.checked }, true));
  els.btnRunMatting.addEventListener("click", runMatting);
  els.btnClearMatting.addEventListener("click", clearMatting);
  bindRangePair(els.rangeMatanyGrow, els.valMatanyGrow, (v) => String(v), "matany_grow");
  bindRangePair(els.rangeMatanyGamma, els.valMatanyGamma, (v) => Number(v).toFixed(2), "matany_gamma");
  els.btnApplyMatteCleanup.addEventListener("click", applyCleanup);

  // Removal
  els.selectRemovalMethod.addEventListener("change", () => {
    syncRemovalParamVisibility();
    updateModelBadges();
    saveSettings({ removal_method: els.selectRemovalMethod.value }, true);
  });
  bindRangePair(els.rangeInpaintGrow, els.valInpaintGrow, (v) => String(v), "inpaint_grow");
  bindRangePair(els.rangeMinimaxSteps, els.valMinimaxSteps, (v) => String(v), "minimax_steps");
  els.selectMinimaxRes.addEventListener("change", () => saveSettings({ minimax_resolution: Number(els.selectMinimaxRes.value) }, true));
  els.chkMinimaxTiling.addEventListener("change", () => saveSettings({ minimax_vae_tiling: els.chkMinimaxTiling.checked }, true));
  els.selectPropainterxRes.addEventListener("change", () => saveSettings({ propainterx_resolution: Number(els.selectPropainterxRes.value) }, true));
  els.btnRunRemoval.addEventListener("click", runRemoval);
  els.btnClearRemoval.addEventListener("click", clearRemoval);

  // Export
  els.btnBrowseExportDir.addEventListener("click", browseExportDir);
  els.btnExport.addEventListener("click", runExport);

  // Job bar & loading overlay cancel buttons
  els.btnJobCancel.addEventListener("click", cancelActiveJob);
  els.btnLoadingCancel.addEventListener("click", cancelActiveJob);
  els.btnBgDecodeCancel.addEventListener("click", cancelActiveJob);
  els.btnJobDismiss.addEventListener("click", () => els.jobBar.classList.add("hidden"));

  // Modals
  els.btnCloseModels.addEventListener("click", () => els.modalModels.classList.add("hidden"));
  els.btnModelsFooterClose.addEventListener("click", () => els.modalModels.classList.add("hidden"));
  els.modalModels.addEventListener("click", (e) => {
    if (e.target === els.modalModels) els.modalModels.classList.add("hidden");
  });
  els.btnCopyModelsDir.addEventListener("click", async () => {
    if (state.modelsDir && (await safeCopy(state.modelsDir))) {
      showToast(t("copiedPath"), "ok", 1400);
    }
  });

  els.btnNcClose.addEventListener("click", () => closeNcModal(false));
  els.btnNcCancel.addEventListener("click", () => closeNcModal(false));
  els.btnNcAgree.addEventListener("click", () => closeNcModal(true));

  els.btnMissingClose.addEventListener("click", () => closeMissingModal(false));
  els.btnMissingCancel.addEventListener("click", () => closeMissingModal(false));
  els.btnMissingDownload.addEventListener("click", () => closeMissingModal(true));

  // Close popovers on outside click
  document.addEventListener("click", (e) => {
    if (!els.clearDropdown.contains(e.target) && e.target !== els.btnClearMenu) {
      els.clearDropdown.classList.add("hidden");
    }
    if (!els.sessionsPopover.contains(e.target) && !els.sessionPill.contains(e.target)) {
      els.sessionsPopover.classList.add("hidden");
    }
  });

  // Resize observer
  if (typeof ResizeObserver !== "undefined") {
    const ro = new ResizeObserver(() => renderCanvas());
    ro.observe(els.canvasStage);
  } else {
    window.addEventListener("resize", () => renderCanvas());
  }

  // Keyboard shortcuts
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      if (!els.modalMissing.classList.contains("hidden")) { closeMissingModal(false); return; }
      if (!els.modalNc.classList.contains("hidden")) { closeNcModal(false); return; }
      if (!els.modalModels.classList.contains("hidden")) { els.modalModels.classList.add("hidden"); return; }
      els.sessionsPopover.classList.add("hidden");
      els.clearDropdown.classList.add("hidden");
      return;
    }

    const tag = (e.target && e.target.tagName) ? e.target.tagName.toLowerCase() : "";
    const inInput = tag === "input" || tag === "textarea" || tag === "select" || e.target?.isContentEditable;
    if (inInput) return;

    if (e.code === "Space") {
      e.preventDefault();
      if (!e.repeat) {
        state.spaceHeld = true;
        state.spaceDragged = false;
        els.canvasStage.classList.add("space-held");
      }
      return;
    }

    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
      e.preventDefault();
      undoPoint();
      return;
    }

    if (e.ctrlKey || e.metaKey || e.altKey) return;

    if (e.key === "ArrowLeft") {
      e.preventDefault();
      stopPlayback();
      goToFrame(state.currentFrame - (e.shiftKey ? 10 : 1));
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      stopPlayback();
      goToFrame(state.currentFrame + (e.shiftKey ? 10 : 1));
    } else if (e.key >= "1" && e.key <= "8") {
      selectObject(Number(e.key) - 1);
    } else if (e.key.toLowerCase() === "f") {
      fitCanvas();
    } else if (e.key.toLowerCase() === "r") {
      els.btnRefresh.click();
    } else if (e.key === "[") {
      els.btnSetIn.click();
    } else if (e.key === "]") {
      els.btnSetOut.click();
    }
  });

  window.addEventListener("keyup", (e) => {
    if (e.code === "Space") {
      const wasDragged = state.spaceDragged;
      state.spaceHeld = false;
      state.spaceDragged = false;
      els.canvasStage.classList.remove("space-held");
      if (!wasDragged) togglePlayback();
    }
  });

  // Heartbeat cleanup
  window.addEventListener("beforeunload", () => {
    if (state.heartbeatTimer) window.clearInterval(state.heartbeatTimer);
    if (state.jobPollTimer) window.clearTimeout(state.jobPollTimer);
    stopPlayback();
  });
}

// ---------- Bootstrap ----------

function startHeartbeat() {
  if (state.heartbeatTimer) window.clearInterval(state.heartbeatTimer);
  const beat = () => {
    if (!state.token) return;
    fetch("/api/heartbeat", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "X-YZSR-Token": state.token,
      },
      body: "{}",
      cache: "no-store",
    }).catch(() => {});
  };
  state.heartbeatTimer = window.setInterval(beat, 30000);
}

async function maybeAutoLoadHostSource() {
  if (
    state.sessionId &&
    !state.autoLoadedSessions.has(state.sessionId) &&
    !isLoadingClip() &&
    !isJobActive(state.activeJob) &&
    !state.session?.status?.loaded &&
    !state.hostContext?.source_missing_reason &&
    state.hostContext?.source_path
  ) {
    state.autoLoadedSessions.add(state.sessionId);
    await loadClipPath(state.hostContext.source_path);
  }
}

async function init() {
  applyStaticI18n();
  syncViewTabs();
  syncRemovalParamVisibility();
  bindEvents();
  startHeartbeat();

  await refreshHealth();
  await Promise.all([refreshModels(), attachOrDiscoverSession()]);
  if (getTotalFrames() > 0) {
    requestFrame(state.currentFrame);
  } else {
    await maybeAutoLoadHostSource();
  }
}

init();
