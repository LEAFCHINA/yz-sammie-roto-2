"""Session storage, Unicode-safe image I/O, frame rendering, and native file picker."""

from __future__ import annotations

import logging
import os
import shutil
import subprocess
import sys
import threading
from pathlib import Path
from typing import Any

import numpy as np

from .config import atomic_write_json, read_json_file, sanitize_session_id, utc_now_iso

try:
    import cv2  # type: ignore
except ImportError:  # pragma: no cover
    cv2 = None  # type: ignore

try:
    from PIL import Image  # type: ignore
except ImportError:  # pragma: no cover
    Image = None  # type: ignore

logger = logging.getLogger("sr2_worker.session")

# Exact upstream Sammie-Roto-2 PALETTE (RGB)
PALETTE: tuple[tuple[int, int, int], ...] = (
    (128, 0, 0),
    (0, 128, 0),
    (128, 128, 0),
    (0, 0, 128),
    (128, 0, 128),
    (0, 128, 128),
    (128, 128, 128),
    (64, 0, 0),
    (191, 0, 0),
    (64, 128, 0),
    (191, 128, 0),
    (64, 0, 128),
    (191, 0, 128),
    (64, 128, 128),
    (191, 128, 128),
    (0, 64, 0),
    (128, 64, 0),
    (0, 191, 0),
    (128, 191, 0),
    (0, 64, 128),
    (128, 64, 128),
)

VALID_VIEWS = frozenset(
    {
        "source",
        "seg_edit",
        "seg_matte",
        "seg_cutout",
        "seg_bgcolor",
        "matting_matte",
        "matting_cutout",
        "matting_bgcolor",
        "removal",
    }
)


def object_color(object_id: int) -> list[int]:
    """Return RGB color triplet matching Sammie-Roto-2 PALETTE."""
    rgb = PALETTE[int(object_id) % len(PALETTE)]
    return [rgb[0], rgb[1], rgb[2]]


# ---------------------------------------------------------------------------
# Windows Unicode-safe image I/O (never uses raw cv2.imread / cv2.imwrite)
# ---------------------------------------------------------------------------


def read_image_bgr(path: Path) -> np.ndarray | None:
    """Read an image file into uint8 HxWx3 BGR using Unicode-safe buffer I/O."""
    if not path.is_file():
        return None
    if cv2 is not None:
        try:
            raw = np.fromfile(str(path), dtype=np.uint8)
            if raw.size == 0:
                return None
            img = cv2.imdecode(raw, cv2.IMREAD_COLOR)
            return img
        except Exception as exc:
            logger.warning("cv2.imdecode failed for %s: %s", path, exc)
    if Image is not None:
        try:
            with Image.open(path) as im:
                rgb = np.asarray(im.convert("RGB"), dtype=np.uint8)
                return rgb[:, :, ::-1].copy()
        except Exception as exc:
            logger.warning("PIL open failed for %s: %s", path, exc)
    return None


def read_mask_gray(path: Path) -> np.ndarray | None:
    """Read a mask/matte file into uint8 HxW grayscale using Unicode-safe buffer I/O."""
    if not path.is_file():
        return None
    if cv2 is not None:
        try:
            raw = np.fromfile(str(path), dtype=np.uint8)
            if raw.size == 0:
                return None
            img = cv2.imdecode(raw, cv2.IMREAD_GRAYSCALE)
            return img
        except Exception as exc:
            logger.warning("cv2 mask decode failed for %s: %s", path, exc)
    if Image is not None:
        try:
            with Image.open(path) as im:
                return np.asarray(im.convert("L"), dtype=np.uint8).copy()
        except Exception as exc:
            logger.warning("PIL mask open failed for %s: %s", path, exc)
    return None


def write_image_png(path: Path, image: np.ndarray, *, compression: int = 1) -> None:
    """Write uint8 BGR (HxWx3), BGRA (HxWx4), or grayscale (HxW) array as PNG safely."""
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = path.with_name(f"{path.name}.tmp.{os.getpid()}.{threading.get_ident()}")
    try:
        if cv2 is not None:
            level = max(0, min(9, int(compression)))
            ok, buf = cv2.imencode(".png", image, [int(cv2.IMWRITE_PNG_COMPRESSION), level])
            if not ok:
                raise IOError(f"cv2.imencode('.png') failed for {path}")
            buf.tofile(str(tmp_path))
        elif Image is not None:
            arr = image
            if arr.ndim == 2:
                mode = "L"
            elif arr.shape[2] == 3:
                arr = arr[:, :, ::-1]
                mode = "RGB"
            elif arr.shape[2] == 4:
                arr = arr[:, :, [2, 1, 0, 3]]
                mode = "RGBA"
            else:
                raise ValueError(f"unsupported image shape: {arr.shape}")
            Image.fromarray(arr, mode=mode).save(tmp_path, format="PNG")
        else:  # pragma: no cover
            raise RuntimeError("Neither opencv-python nor Pillow is installed.")
        os.replace(tmp_path, path)
    finally:
        if tmp_path.exists():
            try:
                tmp_path.unlink()
            except OSError:
                pass


def encode_png_bytes(image: np.ndarray) -> bytes:
    """Encode uint8 grayscale, BGR, or BGRA image directly to PNG bytes."""
    if cv2 is not None:
        ok, buf = cv2.imencode(".png", image)
        if not ok:
            raise IOError("cv2.imencode('.png') failed")
        return bytes(buf.tobytes())
    if Image is not None:
        import io

        bio = io.BytesIO()
        arr = image
        if arr.ndim == 2:
            mode = "L"
        elif arr.shape[2] == 3:
            arr = arr[:, :, ::-1]
            mode = "RGB"
        elif arr.shape[2] == 4:
            arr = arr[:, :, [2, 1, 0, 3]]
            mode = "RGBA"
        else:
            raise ValueError(f"unsupported image shape: {arr.shape}")
        Image.fromarray(arr, mode=mode).save(bio, format="PNG")
        return bio.getvalue()
    raise RuntimeError("Neither opencv-python nor Pillow is installed.")


def resize_max_dim(image: np.ndarray, max_dim: int) -> np.ndarray:
    """Downscale image preserving aspect ratio when max(H, W) > max_dim."""
    if max_dim <= 0:
        return image
    h, w = image.shape[:2]
    longest = max(h, w)
    if longest <= max_dim:
        return image
    scale = max_dim / float(longest)
    new_w = max(1, int(round(w * scale)))
    new_h = max(1, int(round(h * scale)))
    if cv2 is not None:
        return cv2.resize(image, (new_w, new_h), interpolation=cv2.INTER_AREA)
    assert Image is not None
    if image.ndim == 2:
        return np.asarray(Image.fromarray(image).resize((new_w, new_h), Image.BILINEAR))
    if image.shape[2] == 4:
        rgba = image[:, :, [2, 1, 0, 3]]
        out = np.asarray(Image.fromarray(rgba).resize((new_w, new_h), Image.BILINEAR))
        return out[:, :, [2, 1, 0, 3]]
    rgb = image[:, :, ::-1]
    out = np.asarray(Image.fromarray(rgb).resize((new_w, new_h), Image.BILINEAR))
    return out[:, :, ::-1]


# ---------------------------------------------------------------------------
# Cleanup math matching Sammie-Roto-2 v2.5.1 core.py
# ---------------------------------------------------------------------------


def apply_mask_cleanup_ops(
    mask: np.ndarray,
    *,
    holes: int = 0,
    dots: int = 0,
    border_fix: int = 0,
    grow: int = 0,
    antialias: bool = False,
) -> np.ndarray:
    """Apply Sammie-Roto-2 segmentation mask cleanup ops safely."""
    out = mask.copy()
    if cv2 is None:
        return out
    if holes > 0:
        max_hole_area = holes * holes
        contours, hierarchy = cv2.findContours(out, cv2.RETR_CCOMP, cv2.CHAIN_APPROX_SIMPLE)
        if hierarchy is not None:
            for i, contour in enumerate(contours):
                if cv2.contourArea(contour) <= max_hole_area and hierarchy[0][i][3] != -1:
                    cv2.drawContours(out, [contour], -1, 255, thickness=cv2.FILLED)
    if dots > 0:
        max_dot_area = dots * dots
        num_labels, labels, stats, _ = cv2.connectedComponentsWithStats(out, connectivity=8)
        cleaned = np.zeros_like(out)
        for label in range(1, num_labels):
            if stats[label, cv2.CC_STAT_AREA] > max_dot_area:
                cleaned[labels == label] = 255
        out = cleaned
    if border_fix > 0:
        h, w = out.shape[:2]
        b = min(int(border_fix), max(0, (min(h, w) - 1) // 2))
        if b > 0:
            out = cv2.copyMakeBorder(
                out[b : h - b, b : w - b],
                b,
                b,
                b,
                b,
                cv2.BORDER_REPLICATE,
            )
    if grow != 0:
        k = abs(int(grow)) + 1
        kernel = np.ones((k, k), np.uint8)
        out = cv2.dilate(out, kernel, iterations=1) if grow > 0 else cv2.erode(out, kernel, iterations=1)
    if antialias:
        out = cv2.GaussianBlur(out, (3, 3), 0.75)
    return out


def apply_matting_cleanup_ops(
    matte: np.ndarray,
    *,
    matany_grow: int = 0,
    matany_gamma: float = 1.0,
) -> np.ndarray:
    """Apply Sammie-Roto-2 matting cleanup ops safely."""
    out = matte.copy()
    if matany_grow != 0 and cv2 is not None:
        k = abs(int(matany_grow)) + 1
        kernel = np.ones((k, k), np.uint8)
        out = cv2.dilate(out, kernel, iterations=1) if matany_grow > 0 else cv2.erode(out, kernel, iterations=1)
    if abs(float(matany_gamma) - 1.0) > 1e-4 and float(matany_gamma) > 0.0:
        inv_gamma = 1.0 / float(matany_gamma)
        lut = np.array([((i / 255.0) ** inv_gamma) * 255.0 for i in range(256)], dtype=np.float32)
        lut = np.clip(lut + 0.5, 0, 255).astype(np.uint8)
        out = lut[out]
    return out


# ---------------------------------------------------------------------------
# Default state & schema helpers
# ---------------------------------------------------------------------------


def default_session_state(session_id: str, host_context: dict[str, Any] | None = None) -> dict[str, Any]:
    """Create initial session_state.json dict strictly matching protocol.md §4.2."""
    hc = host_context or {}
    return {
        "schema_version": 1,
        "session_id": session_id,
        "revision": 0,
        "updated_at": utc_now_iso(),
        "source": {
            "path": str(hc.get("source_path") or ""),
            "is_sequence": bool(hc.get("source_is_sequence", False)),
            "width": int(hc.get("source_width") or 0),
            "height": int(hc.get("source_height") or 0),
            "fps": float(hc.get("source_fps") or 0.0),
            "total_frames": 0,
            "source_start_frame": 0,
            "layer_in_sec": float(hc.get("layer_in_sec") or 0.0),
            "layer_duration_sec": float(hc.get("layer_duration_sec") or 0.0),
            "layer_offset_sec": float(hc.get("layer_offset_sec") or 0.0),
            "layer_stretch": float(hc.get("layer_stretch") or 1.0),
            "comp_fps": float(hc.get("comp_fps") or 0.0),
        },
        "status": {
            "loaded": False,
            "has_masks": False,
            "has_masks_clean": False,
            "has_matting": False,
            "has_matting_clean": False,
            "has_removal": False,
            "is_propagated": False,
            "is_deduplicated": False,
            "is_matted": False,
            "is_removed": False,
            "matany_combined": False,
        },
        "objects": [],
        "active_object_id": 0,
        "in_point": 0,
        "out_point": 0,
        "sam_model": "Base",
        "matting_model": "MatAnyone2",
        "removal_method": "MiniMax-Remover",
        "cleanup": {
            "holes": 0,
            "dots": 0,
            "border_fix": 0,
            "grow": 0,
            "antialias": False,
            "matany_grow": 0,
            "matany_gamma": 1.0,
        },
        "settings": {
            "matany_res": 1080,
            "matany_overlap": 2,
            "matany_chunk": 16,
            "matany_combined": False,
            "inpaint_grow": 5,
            "minimax_steps": 6,
            "minimax_resolution": 480,
            "minimax_vae_tiling": False,
            "propainterx_resolution": 480,
            "bgcolor": [0, 255, 0],
        },
    }


def _has_pngs_nested(directory: Path) -> bool:
    if not directory.is_dir():
        return False
    for entry in directory.rglob("*.png"):
        if entry.is_file():
            return True
    return False


_LIGHTWEIGHT_FILES: tuple[str, ...] = (
    "session_state.json",
    "points.json",
    "session_settings.conf",
    "object_names.json",
)
_LIGHTWEIGHT_DIRS: tuple[str, ...] = (
    "masks",
    "masks_clean",
    "masks_backup",
    "matting",
    "matting_clean",
    "removal",
)


class SessionStore:
    """Thread-safe multi-session manager supporting project-side storage + local frames_cache."""

    def __init__(
        self,
        sessions_dir: Path,
        frames_cache_dir: Path | None = None,
        exports_dir: Path | None = None,
    ) -> None:
        self.sessions_dir = sessions_dir.resolve()
        self.sessions_dir.mkdir(parents=True, exist_ok=True)
        self.frames_cache_dir = (frames_cache_dir or (self.sessions_dir.parent / "frames_cache")).resolve()
        self.frames_cache_dir.mkdir(parents=True, exist_ok=True)
        self.exports_dir = (exports_dir or (self.sessions_dir.parent / "exports")).resolve()
        self.exports_dir.mkdir(parents=True, exist_ok=True)
        self._registry_file = self.sessions_dir / "_storage_registry.json"
        self._locks_guard = threading.Lock()
        self._session_locks: dict[str, threading.RLock] = {}
        self._storage_map: dict[str, Path] = self._load_storage_registry()

    def _load_storage_registry(self) -> dict[str, Path]:
        raw = read_json_file(self._registry_file, default={})
        out: dict[str, Path] = {}
        if isinstance(raw, dict):
            for k, v in raw.items():
                try:
                    sid = sanitize_session_id(str(k))
                    if v:
                        out[sid] = Path(str(v)).expanduser().resolve()
                except (ValueError, OSError):
                    continue
        return out

    def _save_storage_registry(self) -> None:
        with self._locks_guard:
            data = {sid: str(p) for sid, p in sorted(self._storage_map.items())}
        atomic_write_json(self._registry_file, data)

    def _lock_for(self, session_id: str) -> threading.RLock:
        with self._locks_guard:
            lock = self._session_locks.get(session_id)
            if lock is None:
                lock = threading.RLock()
                self._session_locks[session_id] = lock
            return lock

    def _default_session_dir(self, session_id: str) -> Path:
        sid = sanitize_session_id(session_id)
        target = (self.sessions_dir / sid).resolve()
        if self.sessions_dir not in target.parents:
            raise ValueError(f"session path escapes sessions_dir: {sid}")
        return target

    def session_dir(self, session_id: str) -> Path:
        sid = sanitize_session_id(session_id)
        with self._locks_guard:
            mapped = self._storage_map.get(sid)
        if mapped is not None:
            return mapped
        return self._default_session_dir(sid)

    def frames_dir(self, session_id: str) -> Path:
        """Canonical heavy local decoded-frames cache dir (never inside project_dir)."""
        sid = sanitize_session_id(session_id)
        target = (self.frames_cache_dir / sid / "frames").resolve()
        if self.frames_cache_dir not in target.parents:
            raise ValueError(f"frames path escapes frames_cache_dir: {sid}")
        return target

    def find_frame_path(self, session_id: str, frame_idx: int) -> Path:
        """Return existing decoded frame PNG path (frames_cache first, legacy fallback)."""
        name = f"{frame_idx:05d}.png"
        cached = self.frames_dir(session_id) / name
        if cached.is_file():
            return cached
        legacy = self.session_dir(session_id) / "frames" / name
        if legacy.is_file():
            return legacy
        default_legacy = self._default_session_dir(session_id) / "frames" / name
        if default_legacy.is_file():
            return default_legacy
        return cached

    def effective_frames_dir(self, session_id: str) -> Path:
        """Return canonical frames_cache dir, or legacy frames dir if only legacy exists."""
        cached = self.frames_dir(session_id)
        if _has_pngs_nested(cached):
            return cached
        legacy = self.session_dir(session_id) / "frames"
        if _has_pngs_nested(legacy):
            return legacy
        default_legacy = self._default_session_dir(session_id) / "frames"
        if _has_pngs_nested(default_legacy):
            return default_legacy
        return cached

    def has_frames(self, session_id: str) -> bool:
        return (
            _has_pngs_nested(self.frames_dir(session_id))
            or _has_pngs_nested(self.session_dir(session_id) / "frames")
            or _has_pngs_nested(self._default_session_dir(session_id) / "frames")
        )

    def default_export_dir(self, session_id: str) -> Path:
        """Return default export dir (<project_dir>/YZ_SammieRoto2_Exports or temp exports)."""
        sid = sanitize_session_id(session_id)
        hc = self.read_host_context(sid)
        raw_exp = str(hc.get("default_export_dir") or "").strip()
        if raw_exp:
            return Path(raw_exp).expanduser().resolve()
        proj_dir = str(hc.get("project_dir") or "").strip()
        if proj_dir:
            return (Path(proj_dir).expanduser().resolve() / "YZ_SammieRoto2_Exports").resolve()
        return (self.exports_dir / sid).resolve()

    def _storage_metadata(self, session_id: str, hc: dict[str, Any] | None = None) -> dict[str, str]:
        sid = sanitize_session_id(session_id)
        ctx = hc if hc is not None else self.read_host_context(sid)
        sdir = self.session_dir(sid)
        default_dir = self._default_session_dir(sid)
        mode = str(ctx.get("storage_mode") or "").strip().lower()
        if mode not in ("project", "temp"):
            mode = "project" if sdir != default_dir else "temp"
        proj_path = str(ctx.get("project_path") or "")
        proj_dir = str(ctx.get("project_dir") or "")
        exp_raw = str(ctx.get("default_export_dir") or "").strip()
        if not exp_raw:
            exp_raw = str((Path(proj_dir).expanduser().resolve() / "YZ_SammieRoto2_Exports") if proj_dir else (self.exports_dir / sid))
        return {
            "project_path": proj_path,
            "project_dir": proj_dir,
            "storage_mode": mode,
            "storage_dir": str(sdir),
            "frames_cache_dir": str(self.frames_dir(sid)),
            "default_export_dir": exp_raw,
        }

    def _migrate_session_lightweight(self, session_id: str, src_dir: Path, dst_dir: Path) -> None:
        """Copy lightweight session artifacts from temp/old dir into project storage_dir (never frames/)."""
        if src_dir == dst_dir or not src_dir.is_dir():
            return
        dst_dir.mkdir(parents=True, exist_ok=True)
        for fname in _LIGHTWEIGHT_FILES:
            src_f = src_dir / fname
            dst_f = dst_dir / fname
            if src_f.is_file() and not dst_f.exists():
                shutil.copy2(src_f, dst_f)
        for dname in _LIGHTWEIGHT_DIRS:
            src_d = src_dir / dname
            dst_d = dst_dir / dname
            if src_d.is_dir() and not dst_d.exists():
                shutil.copytree(src_d, dst_d)
        # If legacy frames/ exists in src_dir, relocate heavy cache into local frames_cache/.
        legacy_frames = src_dir / "frames"
        cache_frames = self.frames_dir(session_id)
        if _has_pngs_nested(legacy_frames) and not _has_pngs_nested(cache_frames):
            cache_frames.parent.mkdir(parents=True, exist_ok=True)
            shutil.copytree(legacy_frames, cache_frames, dirs_exist_ok=True)

    def ensure_dirs(self, session_id: str) -> Path:
        sdir = self.session_dir(session_id)
        sdir.mkdir(parents=True, exist_ok=True)
        return sdir

    def state_path(self, session_id: str) -> Path:
        return self.session_dir(session_id) / "session_state.json"

    def host_context_path(self, session_id: str) -> Path:
        return self.session_dir(session_id) / "host_context.json"

    def points_path(self, session_id: str) -> Path:
        return self.session_dir(session_id) / "points.json"

    def settings_conf_path(self, session_id: str) -> Path:
        return self.session_dir(session_id) / "session_settings.conf"

    def object_names_path(self, session_id: str) -> Path:
        return self.session_dir(session_id) / "object_names.json"

    def read_host_context(self, session_id: str) -> dict[str, Any]:
        raw = read_json_file(self.host_context_path(session_id), default={})
        return raw if isinstance(raw, dict) else {}

    def write_host_context(self, session_id: str, hc: dict[str, Any]) -> dict[str, Any]:
        self.ensure_dirs(session_id)
        atomic_write_json(self.host_context_path(session_id), hc)
        return hc

    def read_points(self, session_id: str) -> list[dict[str, Any]]:
        raw = read_json_file(self.points_path(session_id), default=[])
        if not isinstance(raw, list):
            return []
        cleaned: list[dict[str, Any]] = []
        for item in raw:
            if not isinstance(item, dict):
                continue
            try:
                cleaned.append(
                    {
                        "frame": int(item.get("frame", 0)),
                        "object_id": int(item.get("object_id", 0)),
                        "positive": bool(item.get("positive", True)),
                        "x": int(round(float(item.get("x", 0)))),
                        "y": int(round(float(item.get("y", 0)))),
                    }
                )
            except (TypeError, ValueError):
                continue
        return cleaned

    def read_object_names(self, session_id: str) -> dict[str, str]:
        raw = read_json_file(self.object_names_path(session_id), default={})
        if not isinstance(raw, dict):
            return {}
        return {str(k): str(v) for k, v in raw.items()}

    def _build_objects(self, session_id: str, points: list[dict[str, Any]], existing: list[dict[str, Any]] | None = None) -> list[dict[str, Any]]:
        names = self.read_object_names(session_id)
        if existing:
            for obj in existing:
                if isinstance(obj, dict) and "id" in obj and obj.get("name"):
                    names.setdefault(str(obj["id"]), str(obj["name"]))
        counts: dict[int, int] = {}
        for pt in points:
            oid = int(pt["object_id"])
            counts[oid] = counts.get(oid, 0) + 1
        all_ids = sorted(set(counts.keys()) | {int(k) for k in names.keys() if k.isdigit()})
        objects: list[dict[str, Any]] = []
        for oid in all_ids:
            objects.append(
                {
                    "id": oid,
                    "name": names.get(str(oid), f"Object {oid}"),
                    "color": object_color(oid),
                    "point_count": counts.get(oid, 0),
                }
            )
        return objects

    def _sync_settings_conf(self, session_id: str, state: dict[str, Any]) -> None:
        """Keep Sammie-Roto-2 compatible session_settings.conf aligned with session_state.json."""
        src = state.get("source", {})
        st = state.get("status", {})
        cl = state.get("cleanup", {})
        se = state.get("settings", {})
        names = self.read_object_names(session_id)
        conf = {
            "video_file_path": str(src.get("path") or ""),
            "frame_format": "png",
            "video_width": int(src.get("width") or 0),
            "video_height": int(src.get("height") or 0),
            "video_fps": float(src.get("fps") or 0.0),
            "total_frames": int(src.get("total_frames") or 0),
            "color_space": 1,
            "in_point": int(state.get("in_point", 0)),
            "out_point": int(state.get("out_point", 0)),
            "sequence_start_frame": int(src.get("source_start_frame") or 0),
            "selected_object_id": int(state.get("active_object_id", 0)),
            "object_names": names,
            "sam_model": str(state.get("sam_model", "Base")),
            "holes": int(cl.get("holes", 0)),
            "dots": int(cl.get("dots", 0)),
            "border_fix": int(cl.get("border_fix", 0)),
            "grow": int(cl.get("grow", 0)),
            "antialias": bool(cl.get("antialias", False)),
            "matany_grow": int(cl.get("matany_grow", 0)),
            "matany_gamma": float(cl.get("matany_gamma", 1.0)),
            "matany_model": str(state.get("matting_model", "MatAnyone2")),
            "matany_res": int(se.get("matany_res", 1080)),
            "matany_overlap": int(se.get("matany_overlap", 2)),
            "matany_chunk": int(se.get("matany_chunk", 16)),
            "matany_combined": bool(se.get("matany_combined", False)),
            "removal_method": str(state.get("removal_method", "MiniMax-Remover")),
            "inpaint_grow": int(se.get("inpaint_grow", 5)),
            "minimax_steps": int(se.get("minimax_steps", 6)),
            "minimax_resolution": int(se.get("minimax_resolution", 480)),
            "minimax_vae_tiling": bool(se.get("minimax_vae_tiling", False)),
            "propainterx_resolution": int(se.get("propainterx_resolution", 480)),
            "bgcolor": list(se.get("bgcolor", [0, 255, 0])),
            "is_propagated": bool(st.get("is_propagated", False)),
            "is_deduplicated": bool(st.get("is_deduplicated", False)),
            "is_matted": bool(st.get("is_matted", False)),
            "is_removed": bool(st.get("is_removed", False)),
            "modified_timestamp": str(state.get("updated_at") or utc_now_iso()),
        }
        atomic_write_json(self.settings_conf_path(session_id), conf)

    def read_state(self, session_id: str) -> dict[str, Any]:
        """Lock-free disk read of session_state.json (merged with defaults & live storage meta)."""
        sid = sanitize_session_id(session_id)
        hc = self.read_host_context(sid)
        base = default_session_state(sid, hc)
        raw = read_json_file(self.state_path(sid), default=None)
        if isinstance(raw, dict):
            for k in ("schema_version", "session_id", "revision", "updated_at", "active_object_id", "in_point", "out_point", "sam_model", "matting_model", "removal_method", "objects"):
                if k in raw:
                    base[k] = raw[k]
            for sect in ("source", "status", "cleanup", "settings"):
                if isinstance(raw.get(sect), dict):
                    base[sect].update(raw[sect])
        base.update(self._storage_metadata(sid, hc))
        return base

    def attach(self, session_id: str, host_context: dict[str, Any] | None = None) -> dict[str, Any]:
        """Create/attach a session, registering project-side storage & migrating unsaved artifacts."""
        sid = sanitize_session_id(session_id)
        with self._lock_for(sid):
            prev_dir = self.session_dir(sid)
            default_dir = self._default_session_dir(sid)
            incoming_hc = host_context if isinstance(host_context, dict) else {}

            # Determine target lightweight storage directory (never contains frames/).
            raw_storage_dir = str(incoming_hc.get("storage_dir") or "").strip()
            raw_proj_dir = str(incoming_hc.get("project_dir") or "").strip()
            raw_mode = str(incoming_hc.get("storage_mode") or "").strip().lower()
            target_dir = prev_dir
            registry_changed = False

            if raw_storage_dir:
                target_dir = Path(raw_storage_dir).expanduser().resolve()
                if not raw_mode:
                    raw_mode = "project" if target_dir != default_dir else "temp"
            elif raw_mode == "project" and raw_proj_dir:
                target_dir = (Path(raw_proj_dir).expanduser().resolve() / "YZ_SammieRoto2" / sid).resolve()
            elif raw_mode == "temp":
                target_dir = default_dir

            if target_dir != prev_dir or (raw_storage_dir and sid not in self._storage_map):
                # Migrate unsaved temp artifacts (or prior storage_dir) into target_dir safely.
                for cand in (prev_dir, default_dir):
                    if cand != target_dir and cand.is_dir():
                        self._migrate_session_lightweight(sid, cand, target_dir)
                with self._locks_guard:
                    self._storage_map[sid] = target_dir
                registry_changed = True

            target_dir.mkdir(parents=True, exist_ok=True)
            if registry_changed:
                self._save_storage_registry()

            if incoming_hc:
                merged_hc = dict(self.read_host_context(sid))
                merged_hc.update(incoming_hc)
                merged_hc["session_id"] = sid
                merged_hc.update(self._storage_metadata(sid, merged_hc))
                self.write_host_context(sid, merged_hc)

            state_file = self.state_path(sid)
            if not state_file.is_file():
                state = default_session_state(sid, self.read_host_context(sid))
                state.update(self._storage_metadata(sid))
                atomic_write_json(state_file, state)
                self._sync_settings_conf(sid, state)
            else:
                state = self.read_state(sid)
            return state

    def save_state(self, session_id: str, state: dict[str, Any], *, bump_revision: bool = True) -> dict[str, Any]:
        """Atomically persist session_state.json, optionally incrementing revision."""
        sid = sanitize_session_id(session_id)
        with self._lock_for(sid):
            self.ensure_dirs(sid)
            if bump_revision:
                current = read_json_file(self.state_path(sid), default={})
                prev_rev = int(current.get("revision", 0)) if isinstance(current, dict) else 0
                state["revision"] = max(prev_rev, int(state.get("revision", 0))) + 1
            state["session_id"] = sid
            state["updated_at"] = utc_now_iso()
            atomic_write_json(self.state_path(sid), state)
            self._sync_settings_conf(sid, state)
            return state

    def refresh_status_flags(self, session_id: str, state: dict[str, Any]) -> dict[str, Any]:
        """Recompute has_* booleans from disk directories."""
        sdir = self.session_dir(session_id)
        st = state.setdefault("status", {})
        st["has_masks"] = _has_pngs_nested(sdir / "masks")
        st["has_masks_clean"] = _has_pngs_nested(sdir / "masks_clean")
        st["has_matting"] = _has_pngs_nested(sdir / "matting")
        st["has_matting_clean"] = _has_pngs_nested(sdir / "matting_clean")
        st["has_removal"] = _has_pngs_nested(sdir / "removal")
        st["loaded"] = self.has_frames(session_id)
        return state

    def list_sessions(self) -> list[dict[str, Any]]:
        """Return summary metadata for temp and registered project-side sessions."""
        seen_ids: set[str] = set()
        if self.sessions_dir.is_dir():
            for child in sorted(self.sessions_dir.iterdir()):
                if not child.is_dir():
                    continue
                try:
                    seen_ids.add(sanitize_session_id(child.name))
                except ValueError:
                    continue
        with self._locks_guard:
            seen_ids.update(self._storage_map.keys())

        items: list[dict[str, Any]] = []
        for sid in sorted(seen_ids):
            if not self.session_dir(sid).is_dir():
                continue
            state = self.read_state(sid)
            src = state.get("source", {})
            st = state.get("status", {})
            items.append(
                {
                    "session_id": sid,
                    "source_path": str(src.get("path") or ""),
                    "total_frames": int(src.get("total_frames") or 0),
                    "revision": int(state.get("revision") or 0),
                    "updated_at": str(state.get("updated_at") or ""),
                    "has_masks": bool(st.get("has_masks", False)),
                    "has_matting": bool(st.get("has_matting", False)),
                    "has_removal": bool(st.get("has_removal", False)),
                    "storage_mode": str(state.get("storage_mode") or "temp"),
                    "storage_dir": str(state.get("storage_dir") or str(self.session_dir(sid))),
                    "frames_cache_dir": str(state.get("frames_cache_dir") or str(self.frames_dir(sid))),
                    "project_path": str(state.get("project_path") or ""),
                    "project_dir": str(state.get("project_dir") or ""),
                    "default_export_dir": str(state.get("default_export_dir") or str(self.default_export_dir(sid))),
                }
            )
        items.sort(key=lambda x: x["updated_at"], reverse=True)
        return items

    # ------------------------------------------------------------------
    # Points, objects & settings
    # ------------------------------------------------------------------

    def add_point(self, session_id: str, frame: int, object_id: int, positive: bool, x: float, y: float) -> tuple[dict[str, Any], list[dict[str, Any]], list[dict[str, Any]], int]:
        sid = sanitize_session_id(session_id)
        with self._lock_for(sid):
            self.attach(sid)
            points = self.read_points(sid)
            pt = {
                "frame": int(frame),
                "object_id": int(object_id),
                "positive": bool(positive),
                "x": int(round(float(x))),
                "y": int(round(float(y))),
            }
            points.append(pt)
            atomic_write_json(self.points_path(sid), points)
            state = self.read_state(sid)
            state["objects"] = self._build_objects(sid, points, state.get("objects"))
            state["active_object_id"] = int(object_id)
            self.save_state(sid, state, bump_revision=True)
            return pt, points, state["objects"], int(state["revision"])

    def remove_point(self, session_id: str, frame: int, object_id: int, x: float, y: float) -> tuple[list[dict[str, Any]], list[dict[str, Any]], int]:
        sid = sanitize_session_id(session_id)
        with self._lock_for(sid):
            self.attach(sid)
            points = self.read_points(sid)
            best_idx = -1
            best_dist = float("inf")
            for idx, pt in enumerate(points):
                if pt["frame"] == int(frame) and pt["object_id"] == int(object_id):
                    d = (pt["x"] - float(x)) ** 2 + (pt["y"] - float(y)) ** 2
                    if d < best_dist:
                        best_dist = d
                        best_idx = idx
            if best_idx >= 0:
                points.pop(best_idx)
            atomic_write_json(self.points_path(sid), points)
            state = self.read_state(sid)
            state["objects"] = self._build_objects(sid, points, state.get("objects"))
            self.save_state(sid, state, bump_revision=True)
            return points, state["objects"], int(state["revision"])

    def undo_point(self, session_id: str) -> tuple[dict[str, Any] | None, list[dict[str, Any]], list[dict[str, Any]], int]:
        sid = sanitize_session_id(session_id)
        with self._lock_for(sid):
            self.attach(sid)
            points = self.read_points(sid)
            removed = points.pop() if points else None
            atomic_write_json(self.points_path(sid), points)
            state = self.read_state(sid)
            state["objects"] = self._build_objects(sid, points, state.get("objects"))
            self.save_state(sid, state, bump_revision=True)
            return removed, points, state["objects"], int(state["revision"])

    def clear_points(self, session_id: str, scope: str, frame: int = 0, object_id: int = 0) -> tuple[list[dict[str, Any]], list[dict[str, Any]], int]:
        sid = sanitize_session_id(session_id)
        with self._lock_for(sid):
            self.attach(sid)
            points = self.read_points(sid)
            sc = (scope or "all").lower()
            if sc == "frame":
                points = [p for p in points if p["frame"] != int(frame)]
            elif sc == "object":
                points = [p for p in points if p["object_id"] != int(object_id)]
            elif sc == "all":
                points = []
            else:
                raise ValueError(f"invalid clear scope: {scope!r}")
            atomic_write_json(self.points_path(sid), points)
            state = self.read_state(sid)
            state["objects"] = self._build_objects(sid, points, state.get("objects"))
            self.save_state(sid, state, bump_revision=True)
            return points, state["objects"], int(state["revision"])

    def rename_object(self, session_id: str, object_id: int, name: str) -> tuple[list[dict[str, Any]], int]:
        sid = sanitize_session_id(session_id)
        clean_name = str(name or "").strip()[:64] or f"Object {int(object_id)}"
        with self._lock_for(sid):
            self.attach(sid)
            names = self.read_object_names(sid)
            names[str(int(object_id))] = clean_name
            atomic_write_json(self.object_names_path(sid), names)
            points = self.read_points(sid)
            state = self.read_state(sid)
            state["objects"] = self._build_objects(sid, points, state.get("objects"))
            for obj in state["objects"]:
                if int(obj["id"]) == int(object_id):
                    obj["name"] = clean_name
            self.save_state(sid, state, bump_revision=True)
            return state["objects"], int(state["revision"])

    def update_settings(self, session_id: str, payload: dict[str, Any]) -> dict[str, Any]:
        """Apply partial settings update conforming to protocol.md §6.2 C."""
        sid = sanitize_session_id(session_id)
        with self._lock_for(sid):
            self.attach(sid)
            state = self.read_state(sid)
            top_map = {
                "sam_model": str,
                "matting_model": str,
                "removal_method": str,
                "in_point": int,
                "out_point": int,
                "active_object_id": int,
            }
            for key, caster in top_map.items():
                if key in payload and payload[key] is not None:
                    state[key] = caster(payload[key])
            if "matany_model" in payload and payload["matany_model"] is not None:
                state["matting_model"] = str(payload["matany_model"])

            cleanup = state.setdefault("cleanup", {})
            for key in ("holes", "dots", "border_fix", "grow", "matany_grow"):
                if key in payload and payload[key] is not None:
                    cleanup[key] = int(payload[key])
            if "antialias" in payload and payload["antialias"] is not None:
                cleanup["antialias"] = bool(payload["antialias"])
            if "matany_gamma" in payload and payload["matany_gamma"] is not None:
                val = float(payload["matany_gamma"])
                cleanup["matany_gamma"] = max(0.05, min(10.0, val))

            settings = state.setdefault("settings", {})
            for key in ("matany_res", "matany_overlap", "matany_chunk", "inpaint_grow", "minimax_steps", "minimax_resolution", "propainterx_resolution"):
                if key in payload and payload[key] is not None:
                    settings[key] = int(payload[key])
            for key in ("matany_combined", "minimax_vae_tiling"):
                if key in payload and payload[key] is not None:
                    settings[key] = bool(payload[key])
            if "bgcolor" in payload and isinstance(payload["bgcolor"], (list, tuple)) and len(payload["bgcolor"]) == 3:
                settings["bgcolor"] = [max(0, min(255, int(c))) for c in payload["bgcolor"]]
            state.setdefault("status", {})["matany_combined"] = bool(settings.get("matany_combined", False))

            # Clamp in/out points if total_frames known
            total = int(state.get("source", {}).get("total_frames") or 0)
            if total > 0:
                state["in_point"] = max(0, min(total - 1, int(state.get("in_point", 0))))
                state["out_point"] = max(state["in_point"], min(total - 1, int(state.get("out_point", total - 1))))

            return self.save_state(sid, state, bump_revision=True)

    def clear_subdir(self, session_id: str, subdir_names: tuple[str, ...], status_keys: dict[str, bool]) -> dict[str, Any]:
        """Remove session output subdirectories and update status flags + revision."""
        sid = sanitize_session_id(session_id)
        with self._lock_for(sid):
            self.attach(sid)
            sdir = self.session_dir(sid)
            for name in subdir_names:
                target = sdir / name
                if target.is_dir():
                    shutil.rmtree(target)
            state = self.read_state(sid)
            self.refresh_status_flags(sid, state)
            for k, v in status_keys.items():
                state.setdefault("status", {})[k] = v
            return self.save_state(sid, state, bump_revision=True)

    # ------------------------------------------------------------------
    # Lock-free frame preview rendering
    # ------------------------------------------------------------------

    def _load_frame_mask_map(
        self,
        sdir: Path,
        folder: str,
        frame_idx: int,
        object_id: int,
        *,
        matany_combined: bool = False,
    ) -> dict[int, np.ndarray]:
        fdir = sdir / folder / f"{frame_idx:05d}"
        if not fdir.is_dir():
            return {}
        result: dict[int, np.ndarray] = {}
        if object_id >= 0:
            p = fdir / f"{object_id}.png"
            m = read_mask_gray(p)
            if m is not None:
                result[object_id] = m
            elif folder.startswith("matting") and matany_combined and (fdir / "0.png").is_file():
                m0 = read_mask_gray(fdir / "0.png")
                if m0 is not None:
                    result[0] = m0
            return result
        for p in sorted(fdir.glob("*.png")):
            stem = p.stem
            if not stem.isdigit():
                continue
            m = read_mask_gray(p)
            if m is not None:
                result[int(stem)] = m
        return result

    def _select_mask_map(self, sdir: Path, state: dict[str, Any], prefer_matting: bool, frame_idx: int, object_id: int) -> dict[int, np.ndarray]:
        st = state.get("status", {})
        combined_flag = bool(st.get("matany_combined", False))
        if prefer_matting:
            folders = ("matting_clean", "matting") if st.get("has_matting_clean") else ("matting",)
        else:
            folders = ("masks_clean", "masks") if st.get("has_masks_clean") else ("masks",)
        for folder in folders:
            found = self._load_frame_mask_map(sdir, folder, frame_idx, object_id, matany_combined=combined_flag)
            if found:
                return found
        return {}

    def _combine_masks(self, masks: dict[int, np.ndarray], height: int, width: int) -> np.ndarray:
        if not masks:
            return np.zeros((height, width), dtype=np.uint8)
        acc = np.zeros((height, width), dtype=np.uint8)
        for m in masks.values():
            if m.shape[:2] != (height, width):
                if cv2 is not None:
                    m = cv2.resize(m, (width, height), interpolation=cv2.INTER_LINEAR)
                elif Image is not None:
                    m = np.asarray(Image.fromarray(m).resize((width, height), Image.BILINEAR))
            acc = np.maximum(acc, m)
        return acc

    def render_frame_png(
        self,
        session_id: str,
        frame_idx: int,
        view: str = "seg_edit",
        object_id: int = -1,
        show_masks: bool = True,
        show_outlines: bool = True,
        max_dim: int = 0,
    ) -> bytes:
        """Render requested preview view as PNG bytes strictly via lock-free disk reads."""
        sid = sanitize_session_id(session_id)
        if view not in VALID_VIEWS:
            raise ValueError(f"unsupported view: {view!r}")
        sdir = self.session_dir(sid)
        state = self.read_state(sid)

        frame_path = self.find_frame_path(sid, frame_idx)
        base_bgr = read_image_bgr(frame_path)
        if base_bgr is None:
            raise FileNotFoundError(f"frame {frame_idx} not found for session {sid}")

        h, w = base_bgr.shape[:2]
        bg_rgb = state.get("settings", {}).get("bgcolor", [0, 255, 0])
        bg_bgr = np.array([int(bg_rgb[2]), int(bg_rgb[1]), int(bg_rgb[0])], dtype=np.float32)

        if view == "source":
            out = base_bgr
        elif view == "removal":
            rem = read_image_bgr(sdir / "removal" / f"{frame_idx:05d}.png")
            out = rem if rem is not None else base_bgr
        elif view == "seg_edit":
            out = base_bgr.copy()
            masks = self._select_mask_map(sdir, state, False, frame_idx, object_id)
            if masks and (show_masks or show_outlines):
                canvas = out.astype(np.float32)
                for oid, m in sorted(masks.items()):
                    if m.shape[:2] != (h, w):
                        m = cv2.resize(m, (w, h), interpolation=cv2.INTER_NEAREST) if cv2 is not None else m
                    rgb = PALETTE[oid % len(PALETTE)]
                    color_bgr = np.array([rgb[2], rgb[1], rgb[0]], dtype=np.float32)
                    if show_masks:
                        alpha = (m.astype(np.float32) / 255.0) * 0.45
                        canvas = canvas * (1.0 - alpha[..., None]) + color_bgr * alpha[..., None]
                out = np.clip(canvas + 0.5, 0, 255).astype(np.uint8)
                if show_outlines and cv2 is not None:
                    for oid, m in sorted(masks.items()):
                        if m.shape[:2] != (h, w):
                            m = cv2.resize(m, (w, h), interpolation=cv2.INTER_NEAREST)
                        contours, _ = cv2.findContours((m > 127).astype(np.uint8), cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
                        rgb = PALETTE[oid % len(PALETTE)]
                        cv2.drawContours(out, contours, -1, (min(255, rgb[2] + 80), min(255, rgb[1] + 80), min(255, rgb[0] + 80)), 2)
        elif view in ("seg_matte", "matting_matte"):
            masks = self._select_mask_map(sdir, state, view.startswith("matting"), frame_idx, object_id)
            combined = self._combine_masks(masks, h, w)
            out = combined
        elif view in ("seg_cutout", "matting_cutout"):
            masks = self._select_mask_map(sdir, state, view.startswith("matting"), frame_idx, object_id)
            combined = self._combine_masks(masks, h, w)
            out = np.dstack([base_bgr, combined])
        elif view in ("seg_bgcolor", "matting_bgcolor"):
            masks = self._select_mask_map(sdir, state, view.startswith("matting"), frame_idx, object_id)
            combined = self._combine_masks(masks, h, w)
            alpha = combined.astype(np.float32)[..., None] / 255.0
            comp = base_bgr.astype(np.float32) * alpha + bg_bgr * (1.0 - alpha)
            out = np.clip(comp + 0.5, 0, 255).astype(np.uint8)
        else:  # pragma: no cover
            out = base_bgr

        if max_dim > 0:
            out = resize_max_dim(out, max_dim)
        return encode_png_bytes(out)


# ---------------------------------------------------------------------------
# Native OS file picker with clean headless fallback
# ---------------------------------------------------------------------------


def browse_native_path(mode: str = "file", title: str = "Select footage") -> dict[str, Any]:
    """Open native OS file/folder dialog; gracefully returns cancelled=True in headless envs."""
    clean_mode = "folder" if str(mode).lower() == "folder" else "file"
    safe_title = str(title or "Select footage")[:120]

    # Prefer tkinter on Windows/Linux in isolated subprocess so GUI thread never blocks daemon.
    if sys.platform == "darwin":
        script = (
            f'POSIX path of (choose folder with prompt "{safe_title.replace(chr(34), "")}")'
            if clean_mode == "folder"
            else f'POSIX path of (choose file with prompt "{safe_title.replace(chr(34), "")}")'
        )
        try:
            proc = subprocess.run(
                ["osascript", "-e", script],
                capture_output=True,
                text=True,
                timeout=120,
                check=False,
            )
            if proc.returncode == 0 and proc.stdout.strip():
                return {"ok": True, "path": proc.stdout.strip(), "cancelled": False}
            return {"ok": True, "path": None, "cancelled": True}
        except (OSError, subprocess.SubprocessError):
            return {"ok": True, "path": None, "cancelled": True}

    if sys.platform == "win32":
        escaped_title = safe_title.replace("'", "''")
        if clean_mode == "folder":
            ps_script = (
                "Add-Type -AssemblyName System.Windows.Forms; "
                "$d = New-Object System.Windows.Forms.FolderBrowserDialog; "
                f"$d.Description = '{escaped_title}'; "
                "if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.SelectedPath) }"
            )
        else:
            ps_script = (
                "Add-Type -AssemblyName System.Windows.Forms; "
                "$d = New-Object System.Windows.Forms.OpenFileDialog; "
                f"$d.Title = '{escaped_title}'; "
                "$d.Filter = 'Media|*.mp4;*.mov;*.mkv;*.avi;*.webm;*.mxf;*.png;*.jpg;*.jpeg;*.tif;*.tiff;*.exr|All Files|*.*'; "
                "if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.FileName) }"
            )
        try:
            proc = subprocess.run(
                ["powershell", "-NoProfile", "-STA", "-Command", ps_script],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=120,
                check=False,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
            picked = proc.stdout.strip()
            if proc.returncode == 0 and picked:
                return {"ok": True, "path": picked, "cancelled": False}
            return {"ok": True, "path": None, "cancelled": True}
        except (OSError, subprocess.SubprocessError):
            return {"ok": True, "path": None, "cancelled": True}

    # Linux headless fallback via zenity if available.
    zenity = shutil.which("zenity")
    if zenity and (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        cmd = [zenity, "--file-selection", f"--title={safe_title}"]
        if clean_mode == "folder":
            cmd.append("--directory")
        try:
            proc = subprocess.run(cmd, capture_output=True, text=True, timeout=120, check=False)
            if proc.returncode == 0 and proc.stdout.strip():
                return {"ok": True, "path": proc.stdout.strip(), "cancelled": False}
        except (OSError, subprocess.SubprocessError):
            pass
    return {"ok": True, "path": None, "cancelled": True}
