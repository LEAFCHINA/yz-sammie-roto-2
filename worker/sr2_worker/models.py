"""Exact v2.5.1 13-model catalog, license consent gates, and streaming MD5 downloader."""

from __future__ import annotations

import hashlib
import os
import threading
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable

from . import VERSION
from .config import DaemonConfig


@dataclass(frozen=True)
class ModelSpec:
    """Immutable metadata entry for one Sammie-Roto-2 v2.5.1 weight file."""

    key: str
    group: str
    display_name: str
    filename: str
    rel_path: str
    url: str
    md5: str
    size_bytes: int
    license: str
    license_id: str
    non_commercial: bool


MODEL_REGISTRY: tuple[ModelSpec, ...] = (
    ModelSpec(
        key="Base",
        group="segmentation",
        display_name="SAM 2.1 Hiera Base+",
        filename="sam2.1_hiera_base_plus.pt",
        rel_path="sam2.1_hiera_base_plus.pt",
        url="https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_base_plus.pt",
        md5="ec7bd7d23d280d5e3cfa45984c02eda5",
        size_bytes=323606802,
        license="Apache-2.0",
        license_id="apache-2.0",
        non_commercial=False,
    ),
    ModelSpec(
        key="Large",
        group="segmentation",
        display_name="SAM 2.1 Hiera Large",
        filename="sam2.1_hiera_large.pt",
        rel_path="sam2.1_hiera_large.pt",
        url="https://dl.fbaipublicfiles.com/segment_anything_2/092824/sam2.1_hiera_large.pt",
        md5="2b30654b6112c42a115563c638d238d9",
        size_bytes=898083611,
        license="Apache-2.0",
        license_id="apache-2.0",
        non_commercial=False,
    ),
    ModelSpec(
        key="Efficient",
        group="segmentation",
        display_name="EfficientTAM S 512x512",
        filename="efficienttam_s_512x512.pt",
        rel_path="efficienttam_s_512x512.pt",
        url="https://huggingface.co/yunyangx/efficient-track-anything/resolve/main/efficienttam_s_512x512.pt",
        md5="962e151a9dca3b75d8228a16e5264010",
        size_bytes=136379145,
        license="Apache-2.0",
        license_id="apache-2.0",
        non_commercial=False,
    ),
    ModelSpec(
        key="Anime",
        group="segmentation",
        display_name="SAM 2.1 Anime v1",
        filename="sam2.1_anime_v1.pt",
        rel_path="sam2.1_anime_v1.pt",
        url="https://huggingface.co/Zarxrax/SAM2Anime/resolve/main/sam2.1_anime_v1.pt",
        md5="ff092cd76b19e127ec021d3e28e08170",
        size_bytes=323641305,
        license="Apache-2.0",
        license_id="apache-2.0",
        non_commercial=False,
    ),
    ModelSpec(
        key="matanyone",
        group="matting",
        display_name="MatAnyone",
        filename="matanyone.pth",
        rel_path="matanyone.pth",
        url="https://github.com/pq-yang/MatAnyone/releases/download/v1.0.0/matanyone.pth",
        md5="a50eeaa149a37509feb45e3d6b06f41d",
        size_bytes=141429992,
        license="S-Lab 1.0 (Non-Commercial)",
        license_id="s-lab-1.0",
        non_commercial=True,
    ),
    ModelSpec(
        key="matanyone2",
        group="matting",
        display_name="MatAnyone 2",
        filename="matanyone2.pth",
        rel_path="matanyone2.pth",
        url="https://github.com/pq-yang/MatAnyone2/releases/download/v1.0.0/matanyone2.pth",
        md5="b1d3cfbb7596ecf3b88391198427ca95",
        size_bytes=141429115,
        license="S-Lab 1.0 (Non-Commercial)",
        license_id="s-lab-1.0",
        non_commercial=True,
    ),
    ModelSpec(
        key="videomama",
        group="matting",
        display_name="VideoMaMa UNet",
        filename="diffusion_pytorch_model.safetensors",
        rel_path="videomama/unet/diffusion_pytorch_model.safetensors",
        url="https://huggingface.co/SammyLim/VideoMaMa/resolve/main/unet/diffusion_pytorch_model.safetensors",
        md5="c8d457d4d5eb90f274bd441df60c8e47",
        size_bytes=6098728544,
        license="CC BY-NC 4.0 (Non-Commercial)",
        license_id="cc-by-nc-4.0",
        non_commercial=True,
    ),
    ModelSpec(
        key="svd_vae",
        group="matting",
        display_name="SVD XT VAE (fp16)",
        filename="diffusion_pytorch_model.fp16.safetensors",
        rel_path="videomama/vae/diffusion_pytorch_model.fp16.safetensors",
        url="https://huggingface.co/stabilityai/stable-video-diffusion-img2vid-xt/resolve/main/vae/diffusion_pytorch_model.fp16.safetensors",
        md5="46a0af9a794fb405221988a7e2b1396b",
        size_bytes=195531910,
        license="Stability AI Community (Non-Commercial)",
        license_id="stability-community",
        non_commercial=True,
    ),
    ModelSpec(
        key="minimax_transformer",
        group="removal",
        display_name="MiniMax-Remover Transformer",
        filename="diffusion_pytorch_model.safetensors",
        rel_path="minimax/transformer/diffusion_pytorch_model.safetensors",
        url="https://huggingface.co/zibojia/minimax-remover/resolve/main/transformer/diffusion_pytorch_model.safetensors",
        md5="183c7a631e831f73f8da64c5c4d83e2f",
        size_bytes=2254157576,
        license="CC BY-NC 4.0 (Non-Commercial)",
        license_id="cc-by-nc-4.0",
        non_commercial=True,
    ),
    ModelSpec(
        key="minimax_vae",
        group="removal",
        display_name="MiniMax-Remover VAE",
        filename="diffusion_pytorch_model.safetensors",
        rel_path="minimax/vae/diffusion_pytorch_model.safetensors",
        url="https://huggingface.co/zibojia/minimax-remover/resolve/main/vae/diffusion_pytorch_model.safetensors",
        md5="3f80444947443d8f36c0ed2497c20c8d",
        size_bytes=507591892,
        license="CC BY-NC 4.0 (Non-Commercial)",
        license_id="cc-by-nc-4.0",
        non_commercial=True,
    ),
    ModelSpec(
        key="propainter",
        group="removal",
        display_name="ProPainter",
        filename="ProPainter.pth",
        rel_path="propainterx/ProPainter.pth",
        url="https://github.com/sczhou/ProPainter/releases/download/v0.1.0/ProPainter.pth",
        md5="83e3941395917f6c1943dcf2f7655454",
        size_bytes=157780510,
        license="S-Lab 1.0 (Non-Commercial)",
        license_id="s-lab-1.0",
        non_commercial=True,
    ),
    ModelSpec(
        key="flow_completion",
        group="removal",
        display_name="ProPainter Flow Completion",
        filename="recurrent_flow_completion.pth",
        rel_path="propainterx/recurrent_flow_completion.pth",
        url="https://github.com/sczhou/ProPainter/releases/download/v0.1.0/recurrent_flow_completion.pth",
        md5="2879dbdd08fa50c656ff3ff1659dd660",
        size_bytes=20348681,
        license="S-Lab 1.0 (Non-Commercial)",
        license_id="s-lab-1.0",
        non_commercial=True,
    ),
    ModelSpec(
        key="memfof",
        group="removal",
        display_name="MEMFOF Optical Flow",
        filename="model.safetensors",
        rel_path="propainterx/memfof/model.safetensors",
        url="https://huggingface.co/egorchistov/optical-flow-MEMFOF-Tartan-T-TSKH/resolve/main/model.safetensors",
        md5="17ca039b45c73b392ab77e3053fde7db",
        size_bytes=303172564,
        license="BSD-3-Clause",
        license_id="bsd-3-clause",
        non_commercial=False,
    ),
)

MODEL_BY_KEY: dict[str, ModelSpec] = {m.key: m for m in MODEL_REGISTRY}

SAM_MODEL_KEYS: dict[str, list[str]] = {
    "Base": ["Base"],
    "Large": ["Large"],
    "Efficient": ["Efficient"],
    "Anime": ["Anime"],
}

MATTING_MODEL_KEYS: dict[str, list[str]] = {
    "MatAnyone": ["matanyone"],
    "MatAnyone2": ["matanyone2"],
    "VideoMaMa": ["videomama", "svd_vae"],
}

REMOVAL_MODEL_KEYS: dict[str, list[str]] = {
    "MiniMax-Remover": ["minimax_transformer", "minimax_vae"],
    "ProPainterX": ["propainter", "flow_completion", "memfof"],
}


class ModelError(Exception):
    """Base error carrying an HTTP status and machine error code."""

    status: int = 400
    code: str = "model_error"

    def __init__(self, message: str, extra: dict[str, Any] | None = None) -> None:
        super().__init__(message)
        self.message = message
        self.extra = extra or {}


class LicenseConsentRequiredError(ModelError):
    """Raised when an action needs an unaccepted non-commercial license."""

    status = 403
    code = "license_consent_required"

    def __init__(self, required_licenses: list[str], model_keys: list[str]) -> None:
        joined = ", ".join(required_licenses)
        super().__init__(
            f"Non-commercial license consent required before using/downloading ({joined}).",
            extra={"required_licenses": required_licenses, "models": model_keys},
        )
        self.required_licenses = required_licenses
        self.model_keys = model_keys


class ModelNotDownloadedError(ModelError):
    """Raised when required model weight files are absent from models_dir."""

    status = 409
    code = "model_not_downloaded"

    def __init__(self, missing_models: list[str]) -> None:
        joined = ", ".join(missing_models)
        super().__init__(
            f"Required model weights are not downloaded: {joined}",
            extra={"missing_models": missing_models},
        )
        self.missing_models = missing_models


class DownloadCancelledError(Exception):
    """Raised internally when a model download is cancelled."""


def resolve_model_path(models_dir: Path, spec: ModelSpec) -> Path:
    """Resolve destination path safely inside models_dir."""
    root = models_dir.resolve()
    dest = (root / spec.rel_path).resolve()
    if root != dest and root not in dest.parents:
        raise ValueError(f"model path escapes models_dir: {spec.rel_path}")
    return dest


def get_model_disk_status(models_dir: Path, spec: ModelSpec) -> tuple[bool, int]:
    """Return (downloaded, disk_bytes) for a model file."""
    path = resolve_model_path(models_dir, spec)
    try:
        if path.is_file():
            size = int(path.stat().st_size)
            return size > 0, size
    except OSError:
        pass
    return False, 0


def validate_keys(keys: list[str]) -> list[ModelSpec]:
    """Resolve model keys or raise ValueError for unknown entries."""
    specs: list[ModelSpec] = []
    seen: set[str] = set()
    for raw in keys:
        key = str(raw).strip()
        if key not in MODEL_BY_KEY:
            raise ValueError(f"unknown model key: {key!r}")
        if key not in seen:
            specs.append(MODEL_BY_KEY[key])
            seen.add(key)
    return specs


def required_nc_licenses(keys: list[str]) -> list[str]:
    """Return sorted unique non-commercial license IDs required for keys."""
    lids: set[str] = set()
    for spec in validate_keys(keys):
        if spec.non_commercial:
            lids.add(spec.license_id)
    return sorted(lids)


def check_license_consent(cfg: DaemonConfig, keys: list[str], accept_inline: bool = False) -> None:
    """Enforce non-commercial license consent; raises LicenseConsentRequiredError (403)."""
    needed = required_nc_licenses(keys)
    if not needed:
        return
    accepted = cfg.get_accepted_licenses()
    missing = [lid for lid in needed if not accepted.get(lid, False)]
    if missing:
        if accept_inline:
            cfg.set_license_consent(missing, True)
            return
        raise LicenseConsentRequiredError(missing, keys)


def check_models_downloaded(cfg: DaemonConfig, keys: list[str], *, enforce_in_mock: bool = False) -> None:
    """Check required weights exist on disk; raises ModelNotDownloadedError (409)."""
    if cfg.mock and not (cfg.strict_models or enforce_in_mock):
        return
    missing: list[str] = []
    for spec in validate_keys(keys):
        downloaded, _ = get_model_disk_status(cfg.models_dir, spec)
        if not downloaded:
            missing.append(spec.key)
    if missing:
        raise ModelNotDownloadedError(missing)


def list_models(cfg: DaemonConfig) -> dict[str, Any]:
    """Build the GET /api/models payload matching protocol.md."""
    accepted = cfg.get_accepted_licenses()
    entries: list[dict[str, Any]] = []
    for spec in MODEL_REGISTRY:
        downloaded, disk_bytes = get_model_disk_status(cfg.models_dir, spec)
        nc_ok = True if not spec.non_commercial else bool(accepted.get(spec.license_id, False))
        entries.append(
            {
                "key": spec.key,
                "group": spec.group,
                "display_name": spec.display_name,
                "filename": spec.filename,
                "rel_path": spec.rel_path,
                "url": spec.url,
                "md5": spec.md5,
                "size_bytes": spec.size_bytes,
                "license": spec.license,
                "license_id": spec.license_id,
                "non_commercial": spec.non_commercial,
                "nc_accepted": nc_ok,
                "downloaded": downloaded,
                "disk_bytes": disk_bytes,
            }
        )
    return {
        "ok": True,
        "models_dir": str(cfg.models_dir),
        "accepted_nc_licenses": accepted,
        "models": entries,
    }


def delete_model(cfg: DaemonConfig, key: str) -> bool:
    """Delete a downloaded model weight file safely inside models_dir."""
    specs = validate_keys([key])
    if not specs:
        return False
    dest = resolve_model_path(cfg.models_dir, specs[0])
    part = dest.with_name(dest.name + ".part")
    deleted = False
    for target in (dest, part):
        if target.is_file():
            target.unlink()
            deleted = True
    return deleted


ProgressCallback = Callable[[dict[str, Any]], None]


def download_stream_to_file(
    *,
    url: str,
    dest_path: Path,
    expected_size: int = 0,
    expected_md5: str = "",
    expected_sha256: str = "",
    progress_cb: ProgressCallback | None = None,
    cancel_event: threading.Event | None = None,
    already_downloaded_base: int = 0,
    overall_total_bytes: int = 0,
    stage: str = "downloading",
    label: str = "",
    chunk_size: int = 256 * 1024,
    timeout: int = 60,
) -> Path:
    """Stream URL -> .part -> checksum verify -> atomic rename with EMA speed/ETA."""
    dest_path.parent.mkdir(parents=True, exist_ok=True)
    part_path = dest_path.with_name(dest_path.name + ".part")

    def _check_cancel() -> None:
        if cancel_event is not None and cancel_event.is_set():
            raise DownloadCancelledError("Download cancelled by user.")

    _check_cancel()

    md5_h = hashlib.md5() if expected_md5 else None
    sha_h = hashlib.sha256() if expected_sha256 else None
    req = urllib.request.Request(
        url,
        headers={"User-Agent": f"yz-sammie-roto-2/{VERSION}"},
    )

    file_bytes = 0
    ema_speed = 0.0
    last_report_t = time.monotonic()
    last_report_b = 0

    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            content_len_hdr = resp.headers.get("Content-Length")
            stream_total = expected_size
            if stream_total <= 0 and content_len_hdr and content_len_hdr.isdigit():
                stream_total = int(content_len_hdr)
            total_all = overall_total_bytes if overall_total_bytes > 0 else stream_total

            with part_path.open("wb") as out:
                while True:
                    _check_cancel()
                    chunk = resp.read(chunk_size)
                    if not chunk:
                        break
                    out.write(chunk)
                    if md5_h is not None:
                        md5_h.update(chunk)
                    if sha_h is not None:
                        sha_h.update(chunk)
                    file_bytes += len(chunk)

                    now = time.monotonic()
                    dt = now - last_report_t
                    if progress_cb is not None and dt >= 0.1:
                        inst_speed = (file_bytes - last_report_b) / max(dt, 1e-6)
                        ema_speed = inst_speed if ema_speed <= 0.0 else (0.25 * inst_speed + 0.75 * ema_speed)
                        done_all = already_downloaded_base + file_bytes
                        frac = (done_all / total_all) if total_all > 0 else 0.0
                        eta = int((total_all - done_all) / ema_speed) if (total_all > done_all and ema_speed > 0.0) else 0
                        progress_cb(
                            {
                                "stage": stage,
                                "progress": max(0.0, min(0.99, frac)),
                                "downloaded_bytes": done_all,
                                "total_bytes": total_all,
                                "speed_bps": int(ema_speed),
                                "eta_sec": eta,
                                "message": label or f"Downloading {dest_path.name}",
                            }
                        )
                        last_report_t = now
                        last_report_b = file_bytes
                out.flush()
                try:
                    os.fsync(out.fileno())
                except OSError:
                    pass

        _check_cancel()

        if progress_cb is not None:
            done_all = already_downloaded_base + file_bytes
            total_all = overall_total_bytes if overall_total_bytes > 0 else file_bytes
            progress_cb(
                {
                    "stage": "verifying",
                    "progress": max(0.0, min(0.995, (done_all / total_all) if total_all > 0 else 0.99)),
                    "downloaded_bytes": done_all,
                    "total_bytes": total_all,
                    "speed_bps": int(ema_speed),
                    "eta_sec": 0,
                    "message": f"Verifying {dest_path.name}",
                }
            )

        if expected_size > 0 and file_bytes != expected_size:
            raise ValueError(f"size mismatch for {dest_path.name}: got {file_bytes}, expected {expected_size}")
        if md5_h is not None:
            actual_md5 = md5_h.hexdigest().lower()
            if actual_md5 != expected_md5.lower():
                raise ValueError(f"MD5 mismatch for {dest_path.name}: got {actual_md5}, expected {expected_md5}")
        if sha_h is not None:
            actual_sha = sha_h.hexdigest().lower()
            if actual_sha != expected_sha256.lower():
                raise ValueError(f"SHA-256 mismatch for {dest_path.name}: got {actual_sha}, expected {expected_sha256}")

        os.replace(part_path, dest_path)
        return dest_path
    except DownloadCancelledError:
        try:
            if part_path.exists():
                part_path.unlink()
        except OSError:
            pass
        raise
    except (urllib.error.URLError, OSError, ValueError):
        try:
            if part_path.exists():
                part_path.unlink()
        except OSError:
            pass
        raise


def download_models(
    cfg: DaemonConfig,
    keys: list[str],
    *,
    accept_nc_license: bool = False,
    progress_cb: ProgressCallback | None = None,
    cancel_event: threading.Event | None = None,
) -> list[str]:
    """Download one or more models from MODEL_REGISTRY with consent gate and MD5 check."""
    specs = validate_keys(keys)
    check_license_consent(cfg, [s.key for s in specs], accept_inline=accept_nc_license)

    pending: list[ModelSpec] = []
    for spec in specs:
        downloaded, _ = get_model_disk_status(cfg.models_dir, spec)
        if not downloaded:
            pending.append(spec)

    if not pending:
        if progress_cb is not None:
            progress_cb(
                {
                    "stage": "complete",
                    "progress": 1.0,
                    "downloaded_bytes": 0,
                    "total_bytes": 0,
                    "speed_bps": 0,
                    "message": "All requested models are already downloaded.",
                }
            )
        return []

    total_bytes = sum(s.size_bytes for s in pending)
    completed_bytes = 0
    downloaded_keys: list[str] = []

    for idx, spec in enumerate(pending, start=1):
        if cancel_event is not None and cancel_event.is_set():
            raise DownloadCancelledError("Download cancelled by user.")
        dest = resolve_model_path(cfg.models_dir, spec)
        download_stream_to_file(
            url=spec.url,
            dest_path=dest,
            expected_size=spec.size_bytes,
            expected_md5=spec.md5,
            progress_cb=progress_cb,
            cancel_event=cancel_event,
            already_downloaded_base=completed_bytes,
            overall_total_bytes=total_bytes,
            stage="downloading",
            label=f"[{idx}/{len(pending)}] Downloading {spec.display_name}",
        )
        completed_bytes += spec.size_bytes
        downloaded_keys.append(spec.key)

    if progress_cb is not None:
        progress_cb(
            {
                "stage": "complete",
                "progress": 1.0,
                "downloaded_bytes": completed_bytes,
                "total_bytes": total_bytes,
                "speed_bps": 0,
                "eta_sec": 0,
                "message": f"Downloaded {len(downloaded_keys)} model(s).",
            }
        )
    return downloaded_keys
