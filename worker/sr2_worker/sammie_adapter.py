"""Headless Sammie-Roto-2 v2.5.1 engine adapter and deterministic --mock backend."""

from __future__ import annotations

import logging
import math
import os
import shutil
import sys
import threading
import types
from collections import deque
from concurrent.futures import Future, ThreadPoolExecutor
from contextlib import contextmanager
from pathlib import Path
import glob
import re
from typing import Any, Callable, Iterator

import numpy as np

from .config import DaemonConfig
from .models import (
    DownloadCancelledError,
    MATTING_MODEL_KEYS,
    REMOVAL_MODEL_KEYS,
    SAM_MODEL_KEYS,
    check_license_consent,
    check_models_downloaded,
)
from .session import (
    PALETTE,
    SessionStore,
    apply_mask_cleanup_ops,
    apply_matting_cleanup_ops,
    read_image_bgr,
    read_mask_gray,
    write_image_png,
)

try:
    import cv2  # type: ignore
except ImportError:  # pragma: no cover
    cv2 = None  # type: ignore

try:
    import av  # type: ignore
except ImportError:  # pragma: no cover
    av = None  # type: ignore

logger = logging.getLogger("sr2_worker.adapter")

ProgressCB = Callable[[dict[str, Any]], None]

IMAGE_EXTENSIONS = frozenset({".png", ".jpg", ".jpeg", ".bmp", ".tif", ".tiff", ".webp", ".exr"})

_SEQ_PATTERNS: tuple[str, ...] = (
    r"^(.+?)(\d{4,})$",
    r"^(.+?)(\d{3})$",
    r"^(.+?)(\d{2})$",
    r"^(.+?)_(\d+)$",
    r"^(.+?)\-(\d+)$",
    r"^(.+?)\.(\d+)$",
)


def _detect_image_sequence_fast(image_path: str) -> tuple[bool, list[str], str | None]:
    """Pure-stdlib sequence detector matching Sammie-Roto-2 v2.5.1 without importing torch."""
    directory = os.path.dirname(image_path)
    filename = os.path.basename(image_path)
    name, ext = os.path.splitext(filename)
    for pattern in _SEQ_PATTERNS:
        match = re.match(pattern, name)
        if not match:
            continue
        base_name = match.group(1)
        if pattern == r"^(.+?)(\d{4,})$":
            glob_pattern = f"{base_name}*{ext}"
        elif pattern == r"^(.+?)(\d{3})$":
            glob_pattern = f"{base_name}???{ext}"
        elif pattern == r"^(.+?)(\d{2})$":
            glob_pattern = f"{base_name}??{ext}"
        else:
            separator = pattern.split(r"(\d+)")[0][-1]
            glob_pattern = f"{base_name}{separator}*{ext}"
        potential_files = glob.glob(os.path.join(directory, glob_pattern))
        seq_files = [fp for fp in potential_files if re.match(pattern, os.path.splitext(os.path.basename(fp))[0])]

        def _sort_key(p: str) -> tuple[str, int]:
            m = re.match(pattern, os.path.splitext(os.path.basename(p))[0])
            return (m.group(1), int(m.group(2))) if m else (os.path.splitext(os.path.basename(p))[0], 0)

        seq_files.sort(key=_sort_key)
        if len(seq_files) > 1:
            return True, seq_files, base_name
    return False, [], None


def _get_sequence_start_frame_fast(files: list[str]) -> int:
    """Return starting frame number if files are consecutively numbered, else 0."""
    if len(files) < 2:
        return 0
    numbers: list[int] = []
    for path in files:
        stem = os.path.splitext(os.path.basename(path))[0]
        match = re.search(r"(\d+)$", stem)
        if not match:
            return 0
        numbers.append(int(match.group(1)))
    first = numbers[0]
    return first if all(n == first + i for i, n in enumerate(numbers)) else 0


class JobCancelledError(Exception):
    """Raised when an active AI/IO job is cancelled by the user."""


# ---------------------------------------------------------------------------
# Headless Qt shims for Zarxrax/Sammie-Roto-2 v2.5.1
# ---------------------------------------------------------------------------

_THREAD_STATE = threading.local()


def _current_job_ctx() -> tuple[ProgressCB | None, threading.Event | None]:
    return getattr(_THREAD_STATE, "progress_cb", None), getattr(_THREAD_STATE, "cancel_event", None)


class _HeadlessSlider:
    def __init__(self, progress_cb: ProgressCB | None) -> None:
        self._cb = progress_cb
        self._value = 0

    def setValue(self, value: int) -> None:
        self._value = int(value)
        if self._cb is not None:
            self._cb({"current_frame": self._value})

    def value(self) -> int:
        return self._value


class HeadlessParentWindow:
    """Minimal Qt-like parent window shim satisfying Sammie-Roto-2 callbacks."""

    def __init__(self, progress_cb: ProgressCB | None = None) -> None:
        self.frame_slider = _HeadlessSlider(progress_cb)

    def update_image(self, *args: Any, **kwargs: Any) -> None:
        return None


class HeadlessProgressDialog:
    """Drop-in QProgressDialog replacement wired to active job progress & cancel."""

    def __init__(
        self,
        label_text: str = "",
        cancel_button_text: str | None = None,
        minimum: int = 0,
        maximum: int = 100,
        parent: Any = None,
    ) -> None:
        self._label = str(label_text)
        self._min = int(minimum)
        self._max = int(maximum)
        self._val = int(minimum)
        self._cb, self._cancel = _current_job_ctx()

    def _emit(self) -> None:
        if self._cb is None:
            return
        span = max(1, self._max - self._min)
        frac = 0.0 if self._max <= self._min else max(0.0, min(1.0, (self._val - self._min) / span))
        self._cb({"progress": frac, "message": self._label})

    def setValue(self, value: int) -> None:
        self._val = int(value)
        self._emit()

    def setLabelText(self, text: str) -> None:
        self._label = str(text)
        self._emit()

    def setRange(self, minimum: int, maximum: int) -> None:
        self._min = int(minimum)
        self._max = int(maximum)

    def maximum(self) -> int:
        return self._max

    def minimum(self) -> int:
        return self._min

    def value(self) -> int:
        return self._val

    def setWindowTitle(self, title: str) -> None:
        return None

    def setWindowModality(self, modality: Any) -> None:
        return None

    def setAutoClose(self, flag: bool) -> None:
        return None

    def setAutoReset(self, flag: bool) -> None:
        return None

    def setMinimumDuration(self, ms: int) -> None:
        return None

    def setCancelButton(self, btn: Any) -> None:
        return None

    def show(self) -> None:
        self._emit()

    def close(self) -> None:
        return None

    def wasCanceled(self) -> bool:
        return bool(self._cancel is not None and self._cancel.is_set())


class HeadlessQApplication:
    """No-op QApplication shim."""

    @staticmethod
    def processEvents(*args: Any, **kwargs: Any) -> None:
        return None

    @staticmethod
    def instance() -> None:
        return None


class HeadlessQMessageBox:
    """No-op QMessageBox shim logging messages instead of opening modal windows."""

    Ok = 1
    Yes = 2
    No = 4
    Cancel = 8

    @staticmethod
    def information(parent: Any, title: str, text: str, *args: Any) -> int:
        logger.info("Sammie info [%s]: %s", title, text)
        return HeadlessQMessageBox.Ok

    @staticmethod
    def warning(parent: Any, title: str, text: str, *args: Any) -> int:
        logger.warning("Sammie warning [%s]: %s", title, text)
        return HeadlessQMessageBox.Ok

    @staticmethod
    def critical(parent: Any, title: str, text: str, *args: Any) -> int:
        logger.error("Sammie error [%s]: %s", title, text)
        return HeadlessQMessageBox.Ok

    @staticmethod
    def question(parent: Any, title: str, text: str, *args: Any) -> int:
        return HeadlessQMessageBox.Yes


class _HeadlessQtMeta(type):
    def __getattr__(cls, name: str) -> Any:
        if name.startswith("__") and name.endswith("__"):
            raise AttributeError(name)
        return _DummyQtObject

    def __or__(cls, other: Any) -> int:
        return 0

    def __ror__(cls, other: Any) -> int:
        return 0


class _DummyQtObject(metaclass=_HeadlessQtMeta):
    """Permissive dummy base class for unused PySide6 widgets/types in headless mode."""

    def __init__(self, *args: Any, **kwargs: Any) -> None:
        pass

    def __getattr__(self, name: str) -> Any:
        if name.startswith("__") and name.endswith("__"):
            raise AttributeError(name)
        return lambda *args, **kwargs: _DummyQtObject()

    def __call__(self, *args: Any, **kwargs: Any) -> Any:
        return _DummyQtObject()


class _HeadlessQtNamespace(metaclass=_HeadlessQtMeta):
    ApplicationModal = 2
    WindowModal = 1
    NonModal = 0


def _headless_slot(*args: Any, **kwargs: Any) -> Any:
    # Distinguish bare @Slot (function passed directly) from @Slot(int, str) (type args passed).
    if len(args) == 1 and isinstance(args[0], types.FunctionType) and not kwargs:
        return args[0]

    def _decorator(fn: Any) -> Any:
        return fn

    return _decorator


class _HeadlessSignal:
    def __init__(self, *args: Any, **kwargs: Any) -> None:
        pass

    def connect(self, *args: Any, **kwargs: Any) -> None:
        return None

    def disconnect(self, *args: Any, **kwargs: Any) -> None:
        return None

    def emit(self, *args: Any, **kwargs: Any) -> None:
        return None


def _make_qt_submodule(name: str, exports: dict[str, Any]) -> types.ModuleType:
    mod = types.ModuleType(name)
    for k, v in exports.items():
        setattr(mod, k, v)

    def _mod_getattr(attr: str) -> Any:
        if attr.startswith("__") and attr.endswith("__"):
            raise AttributeError(attr)
        return _DummyQtObject

    mod.__getattr__ = _mod_getattr  # type: ignore[method-assign]
    return mod


def _install_headless_qt_modules() -> None:
    """Pre-seed headless PySide6 stubs so Sammie-Roto-2 v2.5.1 imports cleanly without GUI libs."""
    existing = sys.modules.get("PySide6.QtWidgets")
    if existing is not None and getattr(existing, "_yz_headless", False):
        return

    pyside = types.ModuleType("PySide6")
    pyside.__path__ = []  # type: ignore[attr-defined]

    qt_core = _make_qt_submodule(
        "PySide6.QtCore",
        {
            "Qt": _HeadlessQtNamespace,
            "QObject": _DummyQtObject,
            "QThread": _DummyQtObject,
            "Signal": _HeadlessSignal,
            "Slot": _headless_slot,
            "pyqtSignal": _HeadlessSignal,
        },
    )
    qt_gui = _make_qt_submodule(
        "PySide6.QtGui",
        {
            "QPixmap": _DummyQtObject,
            "QImage": _DummyQtObject,
        },
    )
    qt_widgets = _make_qt_submodule(
        "PySide6.QtWidgets",
        {
            "QProgressDialog": HeadlessProgressDialog,
            "QApplication": HeadlessQApplication,
            "QMessageBox": HeadlessQMessageBox,
            "QDialog": _DummyQtObject,
            "QWidget": _DummyQtObject,
            "_yz_headless": True,
        },
    )

    pyside.QtCore = qt_core  # type: ignore[attr-defined]
    pyside.QtGui = qt_gui  # type: ignore[attr-defined]
    pyside.QtWidgets = qt_widgets  # type: ignore[attr-defined]

    sys.modules["PySide6"] = pyside
    sys.modules["PySide6.QtCore"] = qt_core
    sys.modules["PySide6.QtGui"] = qt_gui
    sys.modules["PySide6.QtWidgets"] = qt_widgets


# ---------------------------------------------------------------------------
# Export helpers (PNG, EXR, ProRes 4444, MP4)
# ---------------------------------------------------------------------------


def _export_collect_source(
    sdir: Path,
    frames_dir: Path,
    state: dict[str, Any],
    output_type: str,
    object_id: int,
    frame_idx: int,
) -> np.ndarray | None:
    """Load the image array to export for a single session frame."""
    st = state.get("status", {})
    base_path = frames_dir / f"{frame_idx:05d}.png"
    if not base_path.is_file():
        base_path = sdir / "frames" / f"{frame_idx:05d}.png"
    base = read_image_bgr(base_path)
    if output_type == "removal":
        rem = read_image_bgr(sdir / "removal" / f"{frame_idx:05d}.png")
        return rem if rem is not None else base

    if base is None:
        return None
    h, w = base.shape[:2]
    is_matting = output_type.startswith("matting")
    folders = (
        ("matting_clean", "matting") if (is_matting and st.get("has_matting_clean"))
        else ("matting",) if is_matting
        else ("masks_clean", "masks") if st.get("has_masks_clean")
        else ("masks",)
    )
    combined = np.zeros((h, w), dtype=np.uint8)
    for folder in folders:
        fdir = sdir / folder / f"{frame_idx:05d}"
        if not fdir.is_dir():
            continue
        if object_id >= 0:
            p = fdir / f"{object_id}.png"
            m = read_mask_gray(p)
            if m is None and is_matting and bool(st.get("matany_combined", False)) and (fdir / "0.png").is_file():
                m = read_mask_gray(fdir / "0.png")
            if m is not None:
                combined = m
                break
        else:
            found_any = False
            for p in sorted(fdir.glob("*.png")):
                m = read_mask_gray(p)
                if m is not None:
                    combined = np.maximum(combined, m)
                    found_any = True
            if found_any:
                break

    if output_type in ("matting_matte", "seg_matte"):
        return combined
    # matting_alpha / seg_alpha -> straight BGRA
    return np.dstack([base, combined])


def _write_exr_file(path: Path, image: np.ndarray) -> None:
    """Write an EXR frame using OpenEXR if installed, else cv2 fallback."""
    path.parent.mkdir(parents=True, exist_ok=True)
    if image.ndim == 2:
        f32 = (image.astype(np.float32) / 255.0)
        channels = {"Y": f32}
    elif image.shape[2] == 4:
        rgb = image[:, :, [2, 1, 0]].astype(np.float32) / 255.0
        a = image[:, :, 3].astype(np.float32) / 255.0
        channels = {"RGBA": np.dstack([rgb, a])}
    else:
        rgb = image[:, :, [2, 1, 0]].astype(np.float32) / 255.0
        channels = {"RGB": rgb}

    try:
        import OpenEXR  # type: ignore

        with OpenEXR.File({}, channels) as f:  # type: ignore[call-arg]
            f.write(str(path))
        return
    except Exception:
        pass
    if cv2 is not None:
        arr = (image.astype(np.float32) / 255.0)
        ok, buf = cv2.imencode(".exr", arr)
        if ok:
            buf.tofile(str(path))
            return
    raise RuntimeError("EXR export requires OpenEXR or an OpenEXR-enabled OpenCV build.")


def _export_video_pyav(
    out_path: Path,
    frames: list[np.ndarray],
    fps: float,
    fmt: str,
    progress_cb: ProgressCB | None,
    cancel_event: threading.Event | None,
) -> None:
    if av is None:
        raise RuntimeError(f"Format {fmt!r} requires PyAV (av) to be installed.")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    fps_rational = max(1, int(round(fps or 24.0)))
    is_prores = fmt == "prores4444"
    codec = "prores_ks" if is_prores else "libx264"
    pix_fmt = "yuva444p10le" if (is_prores and frames[0].ndim == 3 and frames[0].shape[2] == 4) else ("yuv444p10le" if is_prores else "yuv420p")

    with av.open(str(out_path), mode="w") as container:
        stream = container.add_stream(codec, rate=fps_rational)
        h, w = frames[0].shape[:2]
        stream.width = w
        stream.height = h
        stream.pix_fmt = pix_fmt
        if is_prores:
            stream.options = {"profile": "4444" if pix_fmt.startswith("yuva") else "3"}
        else:
            stream.options = {"crf": "18"}
        for idx, img in enumerate(frames):
            if cancel_event is not None and cancel_event.is_set():
                raise JobCancelledError("Export cancelled.")
            if img.ndim == 2:
                rgb = np.dstack([img, img, img])
                vframe = av.VideoFrame.from_ndarray(rgb, format="rgb24")
            elif img.shape[2] == 4:
                rgba = img[:, :, [2, 1, 0, 3]]
                vframe = av.VideoFrame.from_ndarray(rgba, format="rgba")
            else:
                rgb = img[:, :, ::-1]
                vframe = av.VideoFrame.from_ndarray(rgb, format="rgb24")
            for packet in stream.encode(vframe):
                container.mux(packet)
            if progress_cb is not None:
                progress_cb(
                    {
                        "stage": "exporting",
                        "progress": (idx + 1) / float(max(1, len(frames))),
                        "current_frame": idx,
                        "total_frames": len(frames),
                        "message": f"Encoding frame {idx + 1}/{len(frames)}",
                    }
                )
        for packet in stream.encode():
            container.mux(packet)


# ---------------------------------------------------------------------------
# Engine adapter (serialized single-GPU lock)
# ---------------------------------------------------------------------------


class SammieAdapter:
    """Serialized headless runner supporting real Sammie-Roto-2 v2.5.1 and --mock mode."""

    def __init__(self, cfg: DaemonConfig, store: SessionStore) -> None:
        self.cfg = cfg
        self.store = store
        self._gpu_lock = threading.RLock()
        self._load_locks_guard = threading.Lock()
        self._load_locks: dict[str, threading.Lock] = {}
        self._active_session_id: str | None = None
        self._real_initialized = False
        self._sam_mgr: Any = None
        self._matting_mgr: Any = None
        self._matting_model_loaded: str | None = None
        self._removal_mgr: Any = None
        self._sammie_core: Any = None
        self._sammie_mod: Any = None
        self._sammie_matting: Any = None
        self._sammie_removal: Any = None
        self._sammie_dedupe: Any = None
        self._sammie_settings: Any = None

    @staticmethod
    def _check_cancel(cancel_event: threading.Event | None) -> None:
        if cancel_event is not None and cancel_event.is_set():
            raise JobCancelledError("Job cancelled by user.")

    # ------------------------------------------------------------------
    # Real v2.5.1 initialization & session binding
    # ------------------------------------------------------------------

    @contextmanager
    def _unicode_cv2_guard(self) -> Iterator[None]:
        """Temporarily wrap cv2.imread/imwrite for non-ASCII Windows paths under _gpu_lock."""
        if cv2 is None or sys.platform != "win32":
            yield
            return
        orig_imread = cv2.imread
        orig_imwrite = cv2.imwrite

        def _safe_imread(filename: str, flags: int = cv2.IMREAD_COLOR) -> np.ndarray | None:
            if isinstance(filename, (str, os.PathLike)) and not str(filename).isascii():
                raw = np.fromfile(str(filename), dtype=np.uint8)
                return cv2.imdecode(raw, flags) if raw.size > 0 else None
            return orig_imread(filename, flags)

        def _safe_imwrite(filename: str, img: np.ndarray, params: Any = None) -> bool:
            if isinstance(filename, (str, os.PathLike)) and not str(filename).isascii():
                ext = Path(str(filename)).suffix or ".png"
                ok, buf = cv2.imencode(ext, img, params or [])
                if ok:
                    buf.tofile(str(filename))
                    return True
                return False
            return orig_imwrite(filename, img, params) if params is not None else orig_imwrite(filename, img)

        cv2.imread = _safe_imread  # type: ignore[assignment]
        cv2.imwrite = _safe_imwrite  # type: ignore[assignment]
        try:
            yield
        finally:
            cv2.imread = orig_imread  # type: ignore[assignment]
            cv2.imwrite = orig_imwrite  # type: ignore[assignment]

    @contextmanager
    def _autocast_ctx(self) -> Iterator[None]:
        """Enter thread-local torch.autocast on every real GPU inference call."""
        if self.cfg.mock or self._sammie_core is None:
            yield
            return
        torch_mod = sys.modules.get("torch")
        if torch_mod is None:
            yield
            return
        try:
            dev = self._sammie_core.DeviceManager.get_device()
            dtype = self._sammie_core.DeviceManager.get_dtype()
            if dev is not None and dev.type in ("cuda", "mps") and dtype != torch_mod.float32:
                with torch_mod.autocast(device_type=dev.type, dtype=dtype):
                    yield
                return
        except Exception as exc:
            logger.debug("Skipping torch.autocast wrapper: %s", exc)
        yield

    def _ensure_real_engine(self, initial_sdir: Path | None = None) -> None:
        """Import and monkey-patch Sammie-Roto-2 v2.5.1 inside runtime_dir."""
        if self._real_initialized:
            os.chdir(str(self.cfg.runtime_dir))
            return

        rt = self.cfg.runtime_dir.resolve()
        if not (rt / "sammie" / "sammie.py").is_file():
            raise RuntimeError(f"Sammie-Roto-2 v2.5.1 runtime not found at {rt}")

        _install_headless_qt_modules()
        if str(rt) not in sys.path:
            sys.path.insert(0, str(rt))
        os.chdir(str(rt))

        from sammie import core as s_core  # type: ignore
        from sammie import duplicate_frame_handler as s_dedupe  # type: ignore
        from sammie import matting as s_matting  # type: ignore
        from sammie import model_downloader as s_dl  # type: ignore
        from sammie import removal as s_removal  # type: ignore
        from sammie import sammie as s_mod  # type: ignore
        from sammie import settings_manager as s_settings  # type: ignore

        # Patch Qt dialogs & QApplication in every upstream module.
        for mod in (s_mod, s_matting, s_removal, s_dedupe):
            if hasattr(mod, "QProgressDialog"):
                mod.QProgressDialog = HeadlessProgressDialog
            if hasattr(mod, "QApplication"):
                mod.QApplication = HeadlessQApplication
            if hasattr(mod, "QMessageBox"):
                mod.QMessageBox = HeadlessQMessageBox

        # Patch non-EXR read_image path for Unicode safety on Windows.
        orig_read_image = s_mod.read_image

        def _unicode_read_image(path: str) -> np.ndarray | None:
            if not str(path).lower().endswith(".exr"):
                return read_image_bgr(Path(path))
            return orig_read_image(path)

        s_mod.read_image = _unicode_read_image

        # Replace upstream GUI ensure_models with headless check (explicit download/consent via REST API).
        def _headless_ensure_models(models: Any, parent: Any = None, title: str = "") -> bool:
            keys = [models] if isinstance(models, str) else list(models)
            check_license_consent(self.cfg, keys)
            check_models_downloaded(self.cfg, keys)
            return True

        s_dl.ensure_models = _headless_ensure_models
        s_mod.ensure_models = _headless_ensure_models
        s_matting.ensure_models = _headless_ensure_models
        s_removal.ensure_models = _headless_ensure_models

        # Initialize SettingsManager and force_cpu BEFORE DeviceManager.setup_device().
        init_dir = initial_sdir or (self.cfg.sessions_dir / "_bootstrap")
        init_dir.mkdir(parents=True, exist_ok=True)
        mgr = s_settings.initialize_settings(str(init_dir))
        mgr.set_app_setting("force_cpu", self.cfg.device_pref == "cpu")

        s_core.DeviceManager.setup_device()

        self._sammie_core = s_core
        self._sammie_mod = s_mod
        self._sammie_matting = s_matting
        self._sammie_removal = s_removal
        self._sammie_dedupe = s_dedupe
        self._sammie_settings = s_settings
        self._sam_mgr = s_mod.SamManager()
        self._removal_mgr = s_removal.RemovalManager()
        self._real_initialized = True
        logger.info("Initialized headless Sammie-Roto-2 v2.5.1 engine from %s", rt)

    def _bind_real_session(self, session_id: str) -> Path:
        """Redirect all Sammie-Roto-2 globals to sessions/<session_id>/ (caller holds _gpu_lock)."""
        sdir = self.store.ensure_dirs(session_id)
        self._ensure_real_engine(initial_sdir=sdir)
        if self._active_session_id and self._active_session_id != session_id:
            if self._sam_mgr is not None and self._sam_mgr.predictor is not None:
                self._sam_mgr.inference_state = None
            self._matting_model_loaded = None

        c = self._sammie_core
        c.temp_dir = str(sdir)
        # Light/heavy split: decoded frames ALWAYS live in local frames_cache (legacy fallback if read-only old session).
        c.frames_dir = str(self.store.effective_frames_dir(session_id))
        c.mask_dir = str(sdir / "masks")
        c.backup_dir = str(sdir / "masks_backup")
        c.matting_dir = str(sdir / "matting")
        c.removal_dir = str(sdir / "removal")

        # v2.5.1 duplicate_frame_handler caches its own module-level directory globals!
        d = self._sammie_dedupe
        d.frames_dir = c.frames_dir
        d.mask_dir = c.mask_dir
        d.backup_dir = c.backup_dir

        # Re-initialize SettingsManager pointed at this session directory.
        mgr = self._sammie_settings.initialize_settings(str(sdir))
        mgr.load_session_settings()
        if self.cfg.device_pref == "cpu":
            mgr.set_app_setting("force_cpu", True)

        state = self.store.read_state(session_id)
        src = state.get("source", {})
        c.VideoInfo.width = int(src.get("width") or 0)
        c.VideoInfo.height = int(src.get("height") or 0)
        c.VideoInfo.fps = float(src.get("fps") or 0.0)
        c.VideoInfo.total_frames = int(src.get("total_frames") or 0)
        self._active_session_id = session_id
        return sdir

    def _create_matting_manager_safe(self, model_name: str) -> Any:
        """Instantiate MatAnyManager or VideoMaMaManager with v2.5.1 pipeline=None fix."""
        if model_name == "VideoMaMa":
            mgr = self._sammie_matting.VideoMaMaManager()
            # Upstream v2.5.1 bug: VideoMaMaManager inherits MattingManager.__init__
            # which omits self.pipeline = None, causing AttributeError in unload_matting_model().
            mgr.pipeline = None
            return mgr
        return self._sammie_matting.MatAnyManager()

    # ------------------------------------------------------------------
    # Source loading (real & mock)
    # ------------------------------------------------------------------

    def _load_lock_for(self, session_id: str) -> threading.Lock:
        with self._load_locks_guard:
            lock = self._load_locks.get(session_id)
            if lock is None:
                lock = threading.Lock()
                self._load_locks[session_id] = lock
            return lock

    def load_source(
        self,
        session_id: str,
        source_path: str,
        *,
        use_layer_trim: bool = True,
        start_frame: int | None = None,
        end_frame: int | None = None,
        force_reload: bool = False,
        progress_cb: ProgressCB | None = None,
        cancel_event: threading.Event | None = None,
    ) -> dict[str, Any]:
        with self._load_lock_for(session_id):
            self._check_cancel(cancel_event)
            self.store.attach(session_id)
            frames_dir = self.store.frames_dir(session_id)

            if self.cfg.mock:
                with self._gpu_lock:
                    return self._mock_load_source(
                        session_id,
                        source_path,
                        use_layer_trim=use_layer_trim,
                        start_frame=start_frame,
                        end_frame=end_frame,
                        force_reload=force_reload,
                        progress_cb=progress_cb,
                        cancel_event=cancel_event,
                    )

            if not source_path:
                raise ValueError("source_path is required")
            src_path = Path(source_path).expanduser()
            if not src_path.exists():
                raise FileNotFoundError(f"source_path does not exist: {src_path}")

            if force_reload and frames_dir.is_dir():
                shutil.rmtree(frames_dir)
            frames_dir.mkdir(parents=True, exist_ok=True)

            # Invalidate SAM predictor state briefly under _gpu_lock if reloading active session,
            # without ever holding _gpu_lock or cold-importing PyTorch during CPU frame decoding.
            if self._real_initialized:
                with self._gpu_lock:
                    if self._active_session_id == session_id and self._sam_mgr is not None:
                        self._sam_mgr.inference_state = None

            is_seq = src_path.is_dir() or src_path.suffix.lower() in IMAGE_EXTENSIONS
            hc = self.store.read_host_context(session_id)
            state = self.store.read_state(session_id)

            if progress_cb is not None:
                progress_cb({"stage": "loading_source", "progress": 0.02, "message": f"Opening {src_path.name}"})

            if is_seq:
                target_img = src_path
                candidates: list[Path] = []
                if src_path.is_dir():
                    candidates = sorted(p for p in src_path.iterdir() if p.is_file() and p.suffix.lower() in IMAGE_EXTENSIONS)
                    if not candidates:
                        raise FileNotFoundError(f"No supported image frames in {src_path}")
                    target_img = candidates[0]

                if self._sammie_mod is not None:
                    detected = self._sammie_mod.detect_image_sequence(str(target_img))
                    if isinstance(detected, tuple) and len(detected) >= 2:
                        is_seq_hit, seq_files = bool(detected[0]), list(detected[1] or [])
                        files = seq_files if (is_seq_hit and seq_files) else ([str(p) for p in candidates] if candidates else [str(target_img)])
                    else:
                        files = list(detected) if detected else ([str(p) for p in candidates] if candidates else [str(target_img)])
                    seq_start = int(self._sammie_mod.get_sequence_start_frame(files) or 0)
                else:
                    is_seq_hit, seq_files, _ = _detect_image_sequence_fast(str(target_img))
                    files = seq_files if (is_seq_hit and seq_files) else ([str(p) for p in candidates] if candidates else [str(target_img)])
                    seq_start = _get_sequence_start_frame_fast(files)

                s_idx = max(0, int(start_frame) if start_frame is not None else 0)
                e_idx = min(len(files) - 1, int(end_frame) if end_frame is not None else (len(files) - 1))
                selected = files[s_idx : e_idx + 1]
                if not selected:
                    raise ValueError("Selected frame range is empty.")

                # Only cold-import Sammie-Roto-2 / OpenEXR if an EXR frame is present.
                has_exr = any(str(fp).lower().endswith(".exr") for fp in selected)
                if has_exr and self._sammie_mod is None:
                    with self._gpu_lock:
                        self._bind_real_session(session_id)

                total = len(selected)
                w = h = 0
                max_workers = max(1, min(8, os.cpu_count() or 4))

                def _read_seq_frame(fp: str) -> np.ndarray | None:
                    if fp.lower().endswith(".exr") and self._sammie_mod is not None:
                        with self._gpu_lock, self._unicode_cv2_guard():
                            return self._sammie_mod.read_image(fp)
                    return read_image_bgr(Path(fp))

                def _copy_seq_item(i: int, fp: str) -> tuple[int, int]:
                    img = _read_seq_frame(fp)
                    if img is None:
                        raise IOError(f"Failed to read frame {fp}")
                    write_image_png(frames_dir / f"{i:05d}.png", img, compression=1)
                    return img.shape[1], img.shape[0]

                # Write frame 0 synchronously first so preview is instantly available.
                self._check_cancel(cancel_event)
                w, h = _copy_seq_item(0, selected[0])
                if progress_cb is not None:
                    progress_cb(
                        {
                            "stage": "decoding_frames",
                            "progress": min(0.99, 1.0 / float(total)),
                            "current_frame": 0,
                            "total_frames": total,
                            "preview_ready": True,
                            "message": f"Decoded frame 1/{total}",
                        }
                    )

                if total > 1:
                    completed = 1
                    pending: deque[Future[tuple[int, int]]] = deque()
                    max_in_flight = max_workers * 2
                    with ThreadPoolExecutor(max_workers=max_workers, thread_name_prefix="sr2-seq") as pool:
                        try:
                            for i in range(1, total):
                                self._check_cancel(cancel_event)
                                while len(pending) >= max_in_flight:
                                    pending.popleft().result()
                                    completed += 1
                                    if progress_cb is not None and (completed % 3 == 0 or completed == total):
                                        progress_cb(
                                            {
                                                "stage": "decoding_frames",
                                                "progress": min(0.99, completed / float(total)),
                                                "current_frame": completed - 1,
                                                "total_frames": total,
                                                "preview_ready": True,
                                                "message": f"Decoded frame {completed}/{total}",
                                            }
                                        )
                                pending.append(pool.submit(_copy_seq_item, i, selected[i]))
                            while pending:
                                self._check_cancel(cancel_event)
                                pending.popleft().result()
                                completed += 1
                                if progress_cb is not None and (completed % 3 == 0 or completed == total):
                                    progress_cb(
                                        {
                                            "stage": "decoding_frames",
                                            "progress": min(0.99, completed / float(total)),
                                            "current_frame": completed - 1,
                                            "total_frames": total,
                                            "preview_ready": True,
                                            "message": f"Decoded frame {completed}/{total}",
                                        }
                                    )
                        except JobCancelledError:
                            for fut in pending:
                                fut.cancel()
                            raise

                fps = float(hc.get("source_fps") or hc.get("comp_fps") or 24.0)
                src_start = seq_start + s_idx
            else:
                fps, total, w, h, src_start = self._decode_video_frames(
                    src_path,
                    frames_dir,
                    hc,
                    use_layer_trim=use_layer_trim,
                    start_frame=start_frame,
                    end_frame=end_frame,
                    progress_cb=progress_cb,
                    cancel_event=cancel_event,
                )

            state["source"].update(
                {
                    "path": str(src_path),
                    "is_sequence": bool(is_seq),
                    "width": int(w),
                    "height": int(h),
                    "fps": float(fps),
                    "total_frames": int(total),
                    "source_start_frame": int(src_start),
                }
            )
            state["in_point"] = 0
            state["out_point"] = max(0, int(total) - 1)
            self.store.refresh_status_flags(session_id, state)
            self.store.save_state(session_id, state, bump_revision=True)
            return state

    def _decode_video_frames(
        self,
        src_path: Path,
        frames_dir: Path,
        hc: dict[str, Any],
        *,
        use_layer_trim: bool,
        start_frame: int | None,
        end_frame: int | None,
        progress_cb: ProgressCB | None,
        cancel_event: threading.Event | None,
    ) -> tuple[float, int, int, int, int]:
        """Decode video frames fast using PyAV (preferred) or OpenCV fallback + parallel PNG writes."""
        fps = float(hc.get("source_fps") or 24.0)
        max_workers = max(1, min(8, os.cpu_count() or 4))
        max_in_flight = max_workers * 2

        def _emit_decode(out_idx: int, est_total: int, preview_ready: bool) -> None:
            if progress_cb is None:
                return
            if est_total > 0:
                frac = min(0.99, max(0.01, out_idx / float(est_total)))
                msg = f"Decoded frame {out_idx}/{est_total}"
            else:
                frac = min(0.95, 0.05 + 0.005 * out_idx)
                msg = f"Decoded frame {out_idx}"
            progress_cb(
                {
                    "stage": "decoding_frames",
                    "progress": frac,
                    "current_frame": max(0, out_idx - 1),
                    "total_frames": est_total,
                    "preview_ready": preview_ready,
                    "message": msg,
                }
            )

        if av is not None:
            with av.open(str(src_path)) as container:
                vstream = container.streams.video[0]
                if vstream.average_rate:
                    fps = float(vstream.average_rate)
                trim_s = start_frame
                trim_e = end_frame
                if trim_s is None and use_layer_trim and float(hc.get("layer_duration_sec") or 0.0) > 0:
                    trim_s = max(0, int(round(float(hc.get("layer_in_sec") or 0.0) * fps)))
                    trim_e = trim_s + max(1, int(round(float(hc.get("layer_duration_sec") or 0.0) * fps))) - 1
                src_start = int(trim_s or 0)

                # Estimate total frames upfront so UI progress bar moves accurately from frame 0.
                est_total = 0
                if trim_s is not None and trim_e is not None and trim_e >= trim_s:
                    est_total = int(trim_e - trim_s + 1)
                elif getattr(vstream, "frames", 0) and int(vstream.frames) > 0:
                    est_total = max(1, int(vstream.frames) - src_start)
                elif getattr(vstream, "duration", None) and getattr(vstream, "time_base", None):
                    dur_sec = float(vstream.duration * vstream.time_base)
                    est_total = max(1, int(round(dur_sec * fps)) - src_start)
                elif getattr(container, "duration", None):
                    dur_sec = float(container.duration) / 1_000_000.0
                    est_total = max(1, int(round(dur_sec * fps)) - src_start)

                idx = 0
                out_idx = 0
                w = h = 0
                pending: deque[Future[None]] = deque()
                with ThreadPoolExecutor(max_workers=max_workers, thread_name_prefix="sr2-png") as pool:
                    try:
                        for frame in container.decode(vstream):
                            self._check_cancel(cancel_event)
                            if trim_s is not None and idx < trim_s:
                                idx += 1
                                continue
                            if trim_e is not None and idx > trim_e:
                                break
                            bgr = frame.to_ndarray(format="bgr24")
                            dst = frames_dir / f"{out_idx:05d}.png"
                            if out_idx == 0:
                                h, w = bgr.shape[:2]
                                write_image_png(dst, bgr, compression=1)
                                out_idx = 1
                                idx += 1
                                _emit_decode(out_idx, est_total, True)
                                continue

                            while len(pending) >= max_in_flight:
                                pending.popleft().result()
                            pending.append(pool.submit(write_image_png, dst, bgr, compression=1))
                            out_idx += 1
                            idx += 1
                            if out_idx % 4 == 0 or (est_total > 0 and out_idx == est_total):
                                _emit_decode(out_idx, max(est_total, out_idx), True)
                        while pending:
                            self._check_cancel(cancel_event)
                            pending.popleft().result()
                    except JobCancelledError:
                        for fut in pending:
                            fut.cancel()
                        raise

                if out_idx == 0:
                    raise ValueError(f"No video frames decoded from {src_path}")
                _emit_decode(out_idx, out_idx, True)
                return fps, out_idx, w, h, src_start

        if cv2 is None:
            raise RuntimeError("Neither PyAV nor OpenCV is installed to decode video.")
        cap = cv2.VideoCapture(str(src_path))
        try:
            if not cap.isOpened():
                raise IOError(f"Failed to open video: {src_path}")
            cap_fps = float(cap.get(cv2.CAP_PROP_FPS) or 0.0)
            if cap_fps > 0:
                fps = cap_fps
            total_src = int(cap.get(cv2.CAP_PROP_FRAME_COUNT) or 0)
            trim_s = start_frame
            trim_e = end_frame
            if trim_s is None and use_layer_trim and float(hc.get("layer_duration_sec") or 0.0) > 0:
                trim_s = max(0, int(round(float(hc.get("layer_in_sec") or 0.0) * fps)))
                trim_e = trim_s + max(1, int(round(float(hc.get("layer_duration_sec") or 0.0) * fps))) - 1
            src_start = int(trim_s or 0)
            if trim_s is not None and trim_e is not None and trim_e >= trim_s:
                est_total = int(trim_e - trim_s + 1)
            elif total_src > src_start:
                est_total = int(total_src - src_start)
            else:
                est_total = 0

            if src_start > 0:
                cap.set(cv2.CAP_PROP_POS_FRAMES, src_start)
            out_idx = 0
            abs_idx = src_start
            w = h = 0
            pending = deque()
            with ThreadPoolExecutor(max_workers=max_workers, thread_name_prefix="sr2-png") as pool:
                try:
                    while True:
                        self._check_cancel(cancel_event)
                        if trim_e is not None and abs_idx > trim_e:
                            break
                        ok, frame = cap.read()
                        if not ok:
                            break
                        dst = frames_dir / f"{out_idx:05d}.png"
                        if out_idx == 0:
                            h, w = frame.shape[:2]
                            write_image_png(dst, frame, compression=1)
                            out_idx = 1
                            abs_idx += 1
                            _emit_decode(out_idx, est_total, True)
                            continue
                        while len(pending) >= max_in_flight:
                            pending.popleft().result()
                        pending.append(pool.submit(write_image_png, dst, frame, compression=1))
                        out_idx += 1
                        abs_idx += 1
                        if out_idx % 4 == 0 or (est_total > 0 and out_idx == est_total):
                            _emit_decode(out_idx, max(est_total, out_idx), True)
                    while pending:
                        self._check_cancel(cancel_event)
                        pending.popleft().result()
                except JobCancelledError:
                    for fut in pending:
                        fut.cancel()
                    raise

            if out_idx == 0:
                raise ValueError(f"No video frames decoded from {src_path}")
            _emit_decode(out_idx, out_idx, True)
            return fps, out_idx, w, h, src_start
        finally:
            cap.release()

    # ------------------------------------------------------------------
    # Tracking / Propagation
    # ------------------------------------------------------------------

    def segment_point_preview(self, session_id: str, frame: int, object_id: int) -> None:
        """Update single-frame mask immediately after adding/removing a point."""
        with self._gpu_lock:
            if self.cfg.mock:
                self._mock_segment_frame(session_id, frame, object_id)
                return
            state = self.store.read_state(session_id)
            sam_model = str(state.get("sam_model", "Base"))
            keys = SAM_MODEL_KEYS.get(sam_model, ["Base"])
            check_models_downloaded(self.cfg, keys)
            with self._unicode_cv2_guard(), self._autocast_ctx():
                self._bind_real_session(session_id)
                if self._sam_mgr.predictor is None or self._sam_mgr.loaded_model_name != sam_model:
                    ok = self._sam_mgr.load_segmentation_model(sam_model, parent_window=HeadlessParentWindow())
                    if ok is False:
                        raise RuntimeError(f"Failed to load segmentation model {sam_model}")
                if self._sam_mgr.inference_state is None:
                    self._sam_mgr.initialize_predictor()
                points = self.store.read_points(session_id)
                obj_pts = [p for p in points if p["frame"] == frame and p["object_id"] == object_id]
                if obj_pts:
                    coords = np.array([[p["x"], p["y"]] for p in obj_pts], dtype=np.float32)
                    labels = np.array([1 if p["positive"] else 0 for p in obj_pts], dtype=np.int32)
                    self._sam_mgr.segment_image(frame, object_id, coords, labels)
            state = self.store.read_state(session_id)
            self.store.refresh_status_flags(session_id, state)
            self.store.save_state(session_id, state, bump_revision=True)

    def run_track(
        self,
        session_id: str,
        *,
        direction: str = "full",
        current_frame: int = 0,
        sam_model: str | None = None,
        progress_cb: ProgressCB | None = None,
        cancel_event: threading.Event | None = None,
    ) -> dict[str, Any]:
        state = self.store.read_state(session_id)
        chosen_model = sam_model or str(state.get("sam_model", "Base"))
        if chosen_model not in SAM_MODEL_KEYS:
            raise ValueError(f"unsupported sam_model: {chosen_model!r}")
        check_models_downloaded(self.cfg, SAM_MODEL_KEYS[chosen_model])

        with self._gpu_lock:
            self._check_cancel(cancel_event)
            if self.cfg.mock:
                return self._mock_track(
                    session_id,
                    direction=direction,
                    current_frame=current_frame,
                    sam_model=chosen_model,
                    progress_cb=progress_cb,
                    cancel_event=cancel_event,
                )

            with self._unicode_cv2_guard():
                self._bind_real_session(session_id)
                _THREAD_STATE.progress_cb = progress_cb
                _THREAD_STATE.cancel_event = cancel_event
                parent = HeadlessParentWindow(progress_cb)
                try:
                    with self._autocast_ctx():
                        if self._sam_mgr.predictor is None or self._sam_mgr.loaded_model_name != chosen_model:
                            if not self._sam_mgr.load_segmentation_model(chosen_model, parent_window=parent):
                                raise RuntimeError(f"Failed to load SAM model {chosen_model}")
                        self._sam_mgr.initialize_predictor()
                        points = self.store.read_points(session_id)
                        self._sam_mgr.replay_points(points)
                        d = direction.lower()
                        if d == "full":
                            self._sam_mgr.track_objects(parent)
                        elif d == "forward":
                            self._sam_mgr.track_forward(parent, current_frame)
                        elif d == "backward":
                            self._sam_mgr.track_backward(parent, current_frame)
                        elif d == "step_forward":
                            self._sam_mgr.track_one_frame_forward(parent, current_frame)
                        elif d == "step_backward":
                            self._sam_mgr.track_one_frame_backward(parent, current_frame)
                        else:
                            raise ValueError(f"unsupported track direction: {direction!r}")
                        self._check_cancel(cancel_event)
                finally:
                    _THREAD_STATE.progress_cb = None
                    _THREAD_STATE.cancel_event = None

            state = self.store.read_state(session_id)
            state["sam_model"] = chosen_model
            self.store.refresh_status_flags(session_id, state)
            state["status"]["is_propagated"] = True
            return self.store.save_state(session_id, state, bump_revision=True)

    def clear_tracking(self, session_id: str, keep_points: bool = True) -> dict[str, Any]:
        with self._gpu_lock:
            if not self.cfg.mock and self._real_initialized and self._active_session_id == session_id:
                try:
                    self._sam_mgr.clear_tracking()
                except Exception:
                    pass
            state = self.store.clear_subdir(
                session_id,
                ("masks", "masks_clean", "masks_backup"),
                {"is_propagated": False, "is_deduplicated": False},
            )
            if not keep_points:
                self.store.clear_points(session_id, "all")
                state = self.store.read_state(session_id)
            return state

    # ------------------------------------------------------------------
    # Dedupe & Undo
    # ------------------------------------------------------------------

    def run_dedupe(
        self,
        session_id: str,
        sensitivity: float = 1.0,
        *,
        progress_cb: ProgressCB | None = None,
        cancel_event: threading.Event | None = None,
    ) -> dict[str, Any]:
        with self._gpu_lock:
            self._check_cancel(cancel_event)
            if self.cfg.mock:
                return self._mock_dedupe(session_id, sensitivity=sensitivity, progress_cb=progress_cb, cancel_event=cancel_event)

            with self._unicode_cv2_guard():
                self._bind_real_session(session_id)
                _THREAD_STATE.progress_cb = progress_cb
                _THREAD_STATE.cancel_event = cancel_event
                parent = HeadlessParentWindow(progress_cb)
                try:
                    info: dict[str, Any] = {}
                    ok = self._sammie_dedupe.replace_similar_matte_frames(
                        parent,
                        sensitivity=float(sensitivity),
                        result_info=info,
                    )
                    if ok is False:
                        logger.info("Dedupe reported nothing to do for session %s", session_id)
                finally:
                    _THREAD_STATE.progress_cb = None
                    _THREAD_STATE.cancel_event = None

            state = self.store.read_state(session_id)
            self.store.refresh_status_flags(session_id, state)
            state["status"]["is_deduplicated"] = True
            return self.store.save_state(session_id, state, bump_revision=True)

    def undo_dedupe(self, session_id: str) -> dict[str, Any]:
        with self._gpu_lock:
            sdir = self.store.session_dir(session_id)
            mask_dir = sdir / "masks"
            backup_dir = sdir / "masks_backup"
            if backup_dir.is_dir():
                if not self.cfg.mock and self._real_initialized:
                    self._bind_real_session(session_id)
                    self._sammie_dedupe.restore_backup_mattes(str(mask_dir), str(backup_dir))
                else:
                    if mask_dir.is_dir():
                        shutil.rmtree(mask_dir)
                    shutil.copytree(backup_dir, mask_dir)
                    shutil.rmtree(backup_dir)
            state = self.store.read_state(session_id)
            self.store.refresh_status_flags(session_id, state)
            state["status"]["is_deduplicated"] = False
            return self.store.save_state(session_id, state, bump_revision=True)

    # ------------------------------------------------------------------
    # Matting (MatAnyone / MatAnyone2 / VideoMaMa)
    # ------------------------------------------------------------------

    def run_matting(
        self,
        session_id: str,
        *,
        matting_model: str = "MatAnyone2",
        combined: bool = False,
        res: int = 1080,
        overlap: int = 2,
        chunk: int = 16,
        accept_nc_license: bool = False,
        progress_cb: ProgressCB | None = None,
        cancel_event: threading.Event | None = None,
    ) -> dict[str, Any]:
        if matting_model not in MATTING_MODEL_KEYS:
            raise ValueError(f"unsupported matting_model: {matting_model!r}")
        req_keys = MATTING_MODEL_KEYS[matting_model]
        check_license_consent(self.cfg, req_keys, accept_inline=accept_nc_license)
        check_models_downloaded(self.cfg, req_keys)

        self.store.update_settings(
            session_id,
            {
                "matting_model": matting_model,
                "matany_combined": combined,
                "matany_res": res,
                "matany_overlap": overlap,
                "matany_chunk": chunk,
            },
        )

        with self._gpu_lock:
            self._check_cancel(cancel_event)
            if self.cfg.mock:
                return self._mock_matting(
                    session_id,
                    matting_model=matting_model,
                    combined=combined,
                    progress_cb=progress_cb,
                    cancel_event=cancel_event,
                )

            with self._unicode_cv2_guard():
                self._bind_real_session(session_id)
                _THREAD_STATE.progress_cb = progress_cb
                _THREAD_STATE.cancel_event = cancel_event
                parent = HeadlessParentWindow(progress_cb)
                try:
                    with self._autocast_ctx():
                        # Offload SAM2 to free VRAM before matting.
                        if self._sam_mgr is not None:
                            self._sam_mgr.offload_model_to_cpu()
                        if self._matting_mgr is not None and self._matting_model_loaded != matting_model:
                            self._matting_mgr.unload_matting_model()
                            self._matting_mgr = None
                        if self._matting_mgr is None:
                            self._matting_mgr = self._create_matting_manager_safe(matting_model)
                            self._matting_model_loaded = matting_model
                        if self._matting_mgr.load_matting_model(load_to_cpu=False, parent_window=parent) is False:
                            raise RuntimeError(f"Failed to load matting model {matting_model}")
                        points = self.store.read_points(session_id)
                        self._matting_mgr.run_matting(points, parent, combined=bool(combined))
                        self._check_cancel(cancel_event)
                finally:
                    _THREAD_STATE.progress_cb = None
                    _THREAD_STATE.cancel_event = None
                    if self._matting_mgr is not None:
                        try:
                            self._matting_mgr.unload_matting_model()
                        except Exception:
                            pass
                        self._matting_mgr = None
                        self._matting_model_loaded = None

            state = self.store.read_state(session_id)
            self.store.refresh_status_flags(session_id, state)
            state["status"]["is_matted"] = True
            state["status"]["matany_combined"] = bool(combined)
            return self.store.save_state(session_id, state, bump_revision=True)

    # ------------------------------------------------------------------
    # Object Removal (MiniMax-Remover / ProPainterX — NO removed _cv!)
    # ------------------------------------------------------------------

    def run_removal(
        self,
        session_id: str,
        *,
        removal_method: str = "MiniMax-Remover",
        inpaint_grow: int = 5,
        minimax_steps: int = 6,
        minimax_resolution: int = 480,
        minimax_vae_tiling: bool = False,
        propainterx_resolution: int = 480,
        accept_nc_license: bool = False,
        progress_cb: ProgressCB | None = None,
        cancel_event: threading.Event | None = None,
    ) -> dict[str, Any]:
        if removal_method not in REMOVAL_MODEL_KEYS:
            raise ValueError(f"unsupported removal_method: {removal_method!r}")
        req_keys = REMOVAL_MODEL_KEYS[removal_method]
        check_license_consent(self.cfg, req_keys, accept_inline=accept_nc_license)
        check_models_downloaded(self.cfg, req_keys)

        self.store.update_settings(
            session_id,
            {
                "removal_method": removal_method,
                "inpaint_grow": inpaint_grow,
                "minimax_steps": minimax_steps,
                "minimax_resolution": minimax_resolution,
                "minimax_vae_tiling": minimax_vae_tiling,
                "propainterx_resolution": propainterx_resolution,
            },
        )

        with self._gpu_lock:
            self._check_cancel(cancel_event)
            if self.cfg.mock:
                return self._mock_removal(
                    session_id,
                    removal_method=removal_method,
                    progress_cb=progress_cb,
                    cancel_event=cancel_event,
                )

            with self._unicode_cv2_guard():
                self._bind_real_session(session_id)
                _THREAD_STATE.progress_cb = progress_cb
                _THREAD_STATE.cancel_event = cancel_event
                parent = HeadlessParentWindow(progress_cb)
                try:
                    with self._autocast_ctx():
                        if self._sam_mgr is not None:
                            self._sam_mgr.offload_model_to_cpu()
                        points = self.store.read_points(session_id)
                        if removal_method == "MiniMax-Remover":
                            ok = self._removal_mgr.run_object_removal_minimax(points, parent_window=parent)
                            self._removal_mgr.unload_minimax_model()
                        else:
                            ok = self._removal_mgr.run_object_removal_propainterx(points, parent_window=parent)
                            self._removal_mgr.unload_propainterx_model()
                        self._check_cancel(cancel_event)
                        if ok == 0:
                            raise RuntimeError(f"Object removal ({removal_method}) failed or was cancelled.")
                finally:
                    _THREAD_STATE.progress_cb = None
                    _THREAD_STATE.cancel_event = None

            state = self.store.read_state(session_id)
            self.store.refresh_status_flags(session_id, state)
            state["status"]["is_removed"] = True
            return self.store.save_state(session_id, state, bump_revision=True)

    # ------------------------------------------------------------------
    # Cleanup bake (shared between real & mock)
    # ------------------------------------------------------------------

    def apply_cleanup(
        self,
        session_id: str,
        *,
        progress_cb: ProgressCB | None = None,
        cancel_event: threading.Event | None = None,
    ) -> dict[str, Any]:
        with self._gpu_lock:
            self._check_cancel(cancel_event)
            sdir = self.store.session_dir(session_id)
            state = self.store.read_state(session_id)
            cl = state.get("cleanup", {})
            holes = int(cl.get("holes", 0))
            dots = int(cl.get("dots", 0))
            border_fix = int(cl.get("border_fix", 0))
            grow = int(cl.get("grow", 0))
            antialias = bool(cl.get("antialias", False))
            mat_grow = int(cl.get("matany_grow", 0))
            mat_gamma = float(cl.get("matany_gamma", 1.0))

            seg_active = any((holes > 0, dots > 0, border_fix > 0, grow != 0, antialias))
            mat_active = (mat_grow != 0) or (abs(mat_gamma - 1.0) > 1e-4)

            masks_clean = sdir / "masks_clean"
            matting_clean = sdir / "matting_clean"
            if masks_clean.is_dir():
                shutil.rmtree(masks_clean)
            if matting_clean.is_dir():
                shutil.rmtree(matting_clean)

            tasks: list[tuple[Path, Path, bool]] = []
            if seg_active and (sdir / "masks").is_dir():
                for p in sorted((sdir / "masks").rglob("*.png")):
                    rel = p.relative_to(sdir / "masks")
                    tasks.append((p, masks_clean / rel, False))
            if mat_active and (sdir / "matting").is_dir():
                for p in sorted((sdir / "matting").rglob("*.png")):
                    rel = p.relative_to(sdir / "matting")
                    tasks.append((p, matting_clean / rel, True))

            total = max(1, len(tasks))
            for idx, (src_p, dst_p, is_mat) in enumerate(tasks):
                self._check_cancel(cancel_event)
                m = read_mask_gray(src_p)
                if m is None:
                    continue
                out_m = (
                    apply_matting_cleanup_ops(m, matany_grow=mat_grow, matany_gamma=mat_gamma)
                    if is_mat
                    else apply_mask_cleanup_ops(m, holes=holes, dots=dots, border_fix=border_fix, grow=grow, antialias=antialias)
                )
                write_image_png(dst_p, out_m)
                if progress_cb is not None:
                    progress_cb(
                        {
                            "stage": "baking_cleanup",
                            "progress": (idx + 1) / float(total),
                            "current_frame": idx,
                            "total_frames": len(tasks),
                            "message": f"Baking cleanup {idx + 1}/{len(tasks)}",
                        }
                    )

            self.store.refresh_status_flags(session_id, state)
            return self.store.save_state(session_id, state, bump_revision=True)

    # ------------------------------------------------------------------
    # Export (PNG / EXR / ProRes 4444 / MP4)
    # ------------------------------------------------------------------

    def run_export(
        self,
        session_id: str,
        *,
        output_dir: str,
        output_type: str = "matting_matte",
        fmt: str = "png_seq",
        object_id: int = -1,
        filename_prefix: str = "",
        progress_cb: ProgressCB | None = None,
        cancel_event: threading.Event | None = None,
    ) -> dict[str, Any]:
        valid_types = {"matting_matte", "matting_alpha", "seg_matte", "seg_alpha", "removal"}
        valid_fmts = {"png_seq", "exr_seq", "prores4444", "mp4"}
        if output_type not in valid_types:
            raise ValueError(f"unsupported output_type: {output_type!r}")
        if fmt not in valid_fmts:
            raise ValueError(f"unsupported export format: {fmt!r}")
        if not output_dir:
            raise ValueError("output_dir is required")

        sdir = self.store.session_dir(session_id)
        fdir_cache = self.store.effective_frames_dir(session_id)
        state = self.store.read_state(session_id)
        total = int(state.get("source", {}).get("total_frames") or 0)
        if total <= 0:
            raise ValueError("Session has no loaded frames to export.")

        out_root = Path(output_dir).expanduser().resolve()
        out_root.mkdir(parents=True, exist_ok=True)
        prefix = (filename_prefix or f"{session_id}_{output_type}").strip()
        fps = float(state.get("source", {}).get("fps") or 24.0)
        written: list[str] = []

        if fmt in ("png_seq", "exr_seq"):
            ext = ".png" if fmt == "png_seq" else ".exr"
            for idx in range(total):
                self._check_cancel(cancel_event)
                img = _export_collect_source(sdir, fdir_cache, state, output_type, int(object_id), idx)
                if img is None:
                    continue
                dst = out_root / f"{prefix}_{idx:05d}{ext}"
                if fmt == "png_seq":
                    write_image_png(dst, img)
                else:
                    _write_exr_file(dst, img)
                written.append(str(dst))
                if progress_cb is not None:
                    progress_cb(
                        {
                            "stage": "exporting",
                            "progress": (idx + 1) / float(total),
                            "current_frame": idx,
                            "total_frames": total,
                            "message": f"Exported {idx + 1}/{total}",
                        }
                    )
            return {"output_dir": str(out_root), "format": fmt, "files": len(written), "first_file": written[0] if written else ""}

        frames: list[np.ndarray] = []
        for idx in range(total):
            self._check_cancel(cancel_event)
            img = _export_collect_source(sdir, fdir_cache, state, output_type, int(object_id), idx)
            if img is not None:
                frames.append(img)
        if not frames:
            raise ValueError("No exportable frames found.")
        ext = ".mov" if fmt == "prores4444" else ".mp4"
        out_file = out_root / f"{prefix}{ext}"
        _export_video_pyav(out_file, frames, fps, fmt, progress_cb, cancel_event)
        return {"output_dir": str(out_root), "format": fmt, "output_file": str(out_file), "files": 1}

    # ------------------------------------------------------------------
    # Deterministic --mock engine implementations
    # ------------------------------------------------------------------

    def _mock_generate_frame(self, w: int, h: int, idx: int, total: int) -> np.ndarray:
        y = np.linspace(0, 1, h, dtype=np.float32)[:, None]
        x = np.linspace(0, 1, w, dtype=np.float32)[None, :]
        t = idx / float(max(1, total - 1))
        bg_r = 24.0 + 38.0 * (1.0 - y)
        bg_g = 30.0 + 48.0 * x
        bg_b = 46.0 + 70.0 * y
        bg_b, bg_g, bg_r = np.broadcast_arrays(bg_b, bg_g, bg_r)
        bgr = np.stack([bg_b, bg_g, bg_r], axis=-1).copy()

        cx = int(w * (0.28 + 0.44 * t))
        cy = int(h * (0.50 + 0.08 * math.sin(t * math.pi * 2.0)))
        rx = max(12, int(w * 0.12))
        ry = max(16, int(h * 0.22))
        yy, xx = np.ogrid[:h, :w]
        ellipse = (((xx - cx) / float(rx)) ** 2 + ((yy - cy) / float(ry)) ** 2) <= 1.0
        bgr[ellipse] = np.array([120.0, 195.0, 240.0], dtype=np.float32)
        return np.clip(bgr, 0, 255).astype(np.uint8)

    def _mock_load_source(
        self,
        session_id: str,
        source_path: str,
        *,
        use_layer_trim: bool,
        start_frame: int | None,
        end_frame: int | None,
        force_reload: bool,
        progress_cb: ProgressCB | None,
        cancel_event: threading.Event | None,
    ) -> dict[str, Any]:
        frames_dir = self.store.frames_dir(session_id)
        if force_reload and frames_dir.is_dir():
            shutil.rmtree(frames_dir)
        frames_dir.mkdir(parents=True, exist_ok=True)

        src_str = str(source_path or "mock://synthetic_shot.mp4")
        src_path = Path(src_str)
        w, h, fps, total = 320, 180, 24.0, 12
        src_start = int(start_frame or 0)
        if start_frame is not None and end_frame is not None and end_frame >= start_frame:
            total = max(1, min(60, int(end_frame) - int(start_frame) + 1))

        # If a real image exists in mock mode, copy it; otherwise synthesize deterministic moving subject.
        if src_path.is_file() and src_path.suffix.lower() in IMAGE_EXTENSIONS:
            real_img = read_image_bgr(src_path)
            if real_img is not None:
                h, w = real_img.shape[:2]
                write_image_png(frames_dir / "00000.png", real_img)
                total = 1
            else:
                write_image_png(frames_dir / "00000.png", self._mock_generate_frame(w, h, 0, 1))
                total = 1
        else:
            for idx in range(total):
                self._check_cancel(cancel_event)
                write_image_png(frames_dir / f"{idx:05d}.png", self._mock_generate_frame(w, h, idx, total))
                if progress_cb is not None:
                    progress_cb(
                        {
                            "stage": "decoding_frames",
                            "progress": (idx + 1) / float(total),
                            "current_frame": idx,
                            "total_frames": total,
                            "message": f"[mock] Generated frame {idx + 1}/{total}",
                        }
                    )

        state = self.store.read_state(session_id)
        state["source"].update(
            {
                "path": src_str,
                "is_sequence": bool(src_path.suffix.lower() in IMAGE_EXTENSIONS),
                "width": int(w),
                "height": int(h),
                "fps": float(fps),
                "total_frames": int(total),
                "source_start_frame": int(src_start),
            }
        )
        state["in_point"] = 0
        state["out_point"] = max(0, total - 1)
        self.store.refresh_status_flags(session_id, state)
        return self.store.save_state(session_id, state, bump_revision=True)

    def _mock_mask_for_frame(self, session_id: str, frame_idx: int, object_id: int) -> np.ndarray:
        state = self.store.read_state(session_id)
        w = int(state.get("source", {}).get("width") or 320)
        h = int(state.get("source", {}).get("height") or 180)
        total = max(1, int(state.get("source", {}).get("total_frames") or 1))
        points = [p for p in self.store.read_points(session_id) if p["object_id"] == object_id]
        frame_pts = [p for p in points if p["frame"] == frame_idx and p["positive"]]
        if frame_pts:
            cx = int(sum(p["x"] for p in frame_pts) / len(frame_pts))
            cy = int(sum(p["y"] for p in frame_pts) / len(frame_pts))
        else:
            t = frame_idx / float(max(1, total - 1))
            cx = int(w * (0.28 + 0.44 * t))
            cy = int(h * (0.50 + 0.08 * math.sin(t * math.pi * 2.0)))
        rx = max(10, int(w * 0.12))
        ry = max(12, int(h * 0.22))
        yy, xx = np.ogrid[:h, :w]
        mask = ((((xx - cx) / float(rx)) ** 2 + ((yy - cy) / float(ry)) ** 2) <= 1.0).astype(np.uint8) * 255
        # Carve out negative prompt holes deterministically.
        for np_pt in [p for p in points if p["frame"] == frame_idx and not p["positive"]]:
            hole_r = max(6, int(min(w, h) * 0.05))
            hole = ((xx - np_pt["x"]) ** 2 + (yy - np_pt["y"]) ** 2) <= (hole_r * hole_r)
            mask[hole] = 0
        return mask

    def _mock_segment_frame(self, session_id: str, frame_idx: int, object_id: int) -> None:
        sdir = self.store.session_dir(session_id)
        if not self.store.find_frame_path(session_id, frame_idx).is_file():
            return
        mask = self._mock_mask_for_frame(session_id, frame_idx, object_id)
        write_image_png(sdir / "masks" / f"{frame_idx:05d}" / f"{object_id}.png", mask)
        state = self.store.read_state(session_id)
        self.store.refresh_status_flags(session_id, state)
        self.store.save_state(session_id, state, bump_revision=True)

    def _mock_track(
        self,
        session_id: str,
        *,
        direction: str,
        current_frame: int,
        sam_model: str,
        progress_cb: ProgressCB | None,
        cancel_event: threading.Event | None,
    ) -> dict[str, Any]:
        sdir = self.store.session_dir(session_id)
        state = self.store.read_state(session_id)
        total = int(state.get("source", {}).get("total_frames") or 0)
        if total <= 0:
            raise ValueError("No loaded frames in session.")
        points = self.store.read_points(session_id)
        obj_ids = sorted({int(p["object_id"]) for p in points}) or [int(state.get("active_object_id", 0))]

        d = direction.lower()
        if d == "full":
            frames = list(range(total))
        elif d == "forward":
            frames = list(range(max(0, current_frame), total))
        elif d == "backward":
            frames = list(range(min(total - 1, current_frame), -1, -1))
        elif d == "step_forward":
            frames = [min(total - 1, current_frame + 1)]
        elif d == "step_backward":
            frames = [max(0, current_frame - 1)]
        else:
            raise ValueError(f"unsupported track direction: {direction!r}")

        for idx, fidx in enumerate(frames):
            self._check_cancel(cancel_event)
            for oid in obj_ids:
                mask = self._mock_mask_for_frame(session_id, fidx, oid)
                write_image_png(sdir / "masks" / f"{fidx:05d}" / f"{oid}.png", mask)
            if progress_cb is not None:
                progress_cb(
                    {
                        "stage": "tracking",
                        "progress": (idx + 1) / float(max(1, len(frames))),
                        "current_frame": fidx,
                        "total_frames": len(frames),
                        "message": f"[mock:{sam_model}] Tracked frame {fidx}",
                    }
                )

        state = self.store.read_state(session_id)
        state["sam_model"] = sam_model
        self.store.refresh_status_flags(session_id, state)
        state["status"]["is_propagated"] = True
        return self.store.save_state(session_id, state, bump_revision=True)

    def _mock_dedupe(
        self,
        session_id: str,
        *,
        sensitivity: float,
        progress_cb: ProgressCB | None,
        cancel_event: threading.Event | None,
    ) -> dict[str, Any]:
        sdir = self.store.session_dir(session_id)
        masks_dir = sdir / "masks"
        backup_dir = sdir / "masks_backup"
        if not masks_dir.is_dir():
            raise ValueError("No masks found to deduplicate.")
        if backup_dir.is_dir():
            shutil.rmtree(backup_dir)
        shutil.copytree(masks_dir, backup_dir)

        frame_dirs = sorted(p for p in masks_dir.iterdir() if p.is_dir())
        for idx, fdir in enumerate(frame_dirs):
            self._check_cancel(cancel_event)
            if progress_cb is not None:
                progress_cb(
                    {
                        "stage": "deduplicating",
                        "progress": (idx + 1) / float(max(1, len(frame_dirs))),
                        "current_frame": idx,
                        "total_frames": len(frame_dirs),
                        "message": f"[mock] Dedupe sensitivity={sensitivity:.2f} frame {idx}",
                    }
                )
        state = self.store.read_state(session_id)
        self.store.refresh_status_flags(session_id, state)
        state["status"]["is_deduplicated"] = True
        return self.store.save_state(session_id, state, bump_revision=True)

    def _mock_matting(
        self,
        session_id: str,
        *,
        matting_model: str,
        combined: bool,
        progress_cb: ProgressCB | None,
        cancel_event: threading.Event | None,
    ) -> dict[str, Any]:
        sdir = self.store.session_dir(session_id)
        masks_dir = sdir / "masks"
        if not masks_dir.is_dir():
            raise ValueError("No segmentation masks found. Run tracking first.")
        frame_dirs = sorted(p for p in masks_dir.iterdir() if p.is_dir())
        for idx, fdir in enumerate(frame_dirs):
            self._check_cancel(cancel_event)
            pngs = sorted(fdir.glob("*.png"))
            if combined and pngs:
                acc: np.ndarray | None = None
                for p in pngs:
                    m = read_mask_gray(p)
                    if m is not None:
                        acc = m if acc is None else np.maximum(acc, m)
                if acc is not None:
                    soft = cv2.GaussianBlur(acc, (7, 7), 2.0) if cv2 is not None else acc
                    write_image_png(sdir / "matting" / fdir.name / "0.png", soft)
            else:
                for p in pngs:
                    m = read_mask_gray(p)
                    if m is not None:
                        soft = cv2.GaussianBlur(m, (7, 7), 2.0) if cv2 is not None else m
                        write_image_png(sdir / "matting" / fdir.name / p.name, soft)
            if progress_cb is not None:
                progress_cb(
                    {
                        "stage": "matting",
                        "progress": (idx + 1) / float(max(1, len(frame_dirs))),
                        "current_frame": idx,
                        "total_frames": len(frame_dirs),
                        "message": f"[mock:{matting_model}] Matted frame {idx}",
                    }
                )
        state = self.store.read_state(session_id)
        self.store.refresh_status_flags(session_id, state)
        state["status"]["is_matted"] = True
        state["status"]["matany_combined"] = bool(combined)
        return self.store.save_state(session_id, state, bump_revision=True)

    def _mock_removal(
        self,
        session_id: str,
        *,
        removal_method: str,
        progress_cb: ProgressCB | None,
        cancel_event: threading.Event | None,
    ) -> dict[str, Any]:
        sdir = self.store.session_dir(session_id)
        frames_dir = self.store.effective_frames_dir(session_id)
        frame_paths = sorted(frames_dir.glob("*.png"))
        if not frame_paths:
            raise ValueError("No loaded frames found for object removal.")
        for idx, fp in enumerate(frame_paths):
            self._check_cancel(cancel_event)
            img = read_image_bgr(fp)
            if img is None:
                continue
            out = img.copy()
            fdir = sdir / "masks" / fp.stem
            if fdir.is_dir() and cv2 is not None:
                combined = np.zeros(img.shape[:2], dtype=np.uint8)
                for p in fdir.glob("*.png"):
                    m = read_mask_gray(p)
                    if m is not None:
                        combined = np.maximum(combined, m)
                if np.any(combined > 127):
                    out = cv2.inpaint(img, (combined > 127).astype(np.uint8) * 255, 5, cv2.INPAINT_TELEA)
            write_image_png(sdir / "removal" / fp.name, out)
            if progress_cb is not None:
                progress_cb(
                    {
                        "stage": "removing",
                        "progress": (idx + 1) / float(max(1, len(frame_paths))),
                        "current_frame": idx,
                        "total_frames": len(frame_paths),
                        "message": f"[mock:{removal_method}] Removed frame {idx}",
                    }
                )
        state = self.store.read_state(session_id)
        self.store.refresh_status_flags(session_id, state)
        state["status"]["is_removed"] = True
        return self.store.save_state(session_id, state, bump_revision=True)
