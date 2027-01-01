"""Bootstrap Zarxrax/Sammie-Roto-2 v2.5.1 archive, checkpoints link, and uv venv."""

from __future__ import annotations

import logging
import os
import shutil
import subprocess
import sys
import threading
import zipfile
from pathlib import Path
from typing import Any

from .config import DaemonConfig, detect_default_backend, is_runtime_ready
from .models import DownloadCancelledError, ProgressCallback, download_stream_to_file

logger = logging.getLogger("sr2_worker.bootstrap")

SAMMIE_ARCHIVE_URL = "https://github.com/Zarxrax/Sammie-Roto-2/releases/download/v2.5.1/Sammie-Roto.zip"
SAMMIE_ARCHIVE_SIZE = 7116934
SAMMIE_ARCHIVE_SHA256 = "c921688a755581b7b3b12bd27894f082ea344b2bd39f8002f03bd23bed207cbd"
SAMMIE_ARCHIVE_TOP_DIR = "Sammie-Roto-2"
ALLOWED_BACKENDS = ("cu130", "cu126", "macos", "cpu")


def find_uv_executable() -> str | None:
    """Locate the uv CLI binary on PATH or in standard user install dirs."""
    found = shutil.which("uv")
    if found:
        return found
    candidates = [
        Path.home() / ".local" / "bin" / ("uv.exe" if sys.platform == "win32" else "uv"),
        Path.home() / ".cargo" / "bin" / ("uv.exe" if sys.platform == "win32" else "uv"),
    ]
    for cand in candidates:
        if cand.is_file():
            return str(cand)
    return None


def _is_reparse_or_symlink(path: Path) -> bool:
    """Return True if path is a symlink or Windows directory junction."""
    if path.is_symlink():
        return True
    if sys.platform == "win32":
        try:
            return bool(getattr(os.lstat(path), "st_file_attributes", 0) & 0x0400)
        except OSError:
            return False
    return False


def _remove_link(path: Path) -> None:
    """Remove a symlink or Windows junction without deleting the target's contents."""
    if not _is_reparse_or_symlink(path):
        raise ValueError(f"refusing to unlink non-link path: {path}")
    if sys.platform == "win32" and path.is_dir():
        os.rmdir(path)
    else:
        path.unlink()


def safe_extract_zip(zip_path: Path, dest_dir: Path, strip_prefix: str = SAMMIE_ARCHIVE_TOP_DIR) -> int:
    """Safely extract zip contents into dest_dir, stripping optional top-level folder."""
    dest_root = dest_dir.resolve()
    dest_root.mkdir(parents=True, exist_ok=True)
    extracted = 0

    with zipfile.ZipFile(zip_path, "r") as zf:
        for info in zf.infolist():
            name = info.filename.replace("\\", "/")
            if not name or name.startswith("/") or ".." in name.split("/"):
                raise ValueError(f"unsafe zip entry rejected: {info.filename}")
            if strip_prefix and name.startswith(strip_prefix + "/"):
                rel = name[len(strip_prefix) + 1 :]
            elif strip_prefix and name == strip_prefix:
                continue
            else:
                rel = name
            if not rel:
                continue

            # Preserve any existing virtual environment.
            if rel == ".venv" or rel.startswith(".venv/"):
                continue

            target = (dest_root / rel).resolve()
            if dest_root != target and dest_root not in target.parents:
                raise ValueError(f"zip entry escapes runtime_dir: {info.filename}")

            if info.is_dir() or rel.endswith("/"):
                target.mkdir(parents=True, exist_ok=True)
                continue

            target.parent.mkdir(parents=True, exist_ok=True)
            with zf.open(info, "r") as src, target.open("wb") as dst:
                shutil.copyfileobj(src, dst, length=256 * 1024)
            extracted += 1
    return extracted


def seed_checkpoints_dist(runtime_dir: Path, models_dir: Path) -> int:
    """Move extracted checkpoints/ to checkpoints_dist/ and seed missing files into models_dir."""
    models_dir.mkdir(parents=True, exist_ok=True)
    checkpoints_path = runtime_dir / "checkpoints"
    dist_path = runtime_dir / "checkpoints_dist"

    if checkpoints_path.exists() and not _is_reparse_or_symlink(checkpoints_path):
        if not dist_path.exists():
            shutil.move(str(checkpoints_path), str(dist_path))
        else:
            # Merge any new non-link seed files into checkpoints_dist without clobbering.
            for item in checkpoints_path.rglob("*"):
                rel = item.relative_to(checkpoints_path)
                dst = dist_path / rel
                if item.is_dir():
                    dst.mkdir(parents=True, exist_ok=True)
                elif not dst.exists():
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(item, dst)
            shutil.rmtree(checkpoints_path)

    seeded = 0
    if dist_path.is_dir():
        for src in dist_path.rglob("*"):
            rel = src.relative_to(dist_path)
            dst = models_dir / rel
            if src.is_dir():
                dst.mkdir(parents=True, exist_ok=True)
            elif not dst.exists():
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src, dst)
                seeded += 1
    return seeded


def ensure_checkpoints_link(runtime_dir: Path, models_dir: Path) -> Path:
    """Link <runtime_dir>/checkpoints -> <models_dir> via junction (Win) or symlink (POSIX)."""
    models_dir.mkdir(parents=True, exist_ok=True)
    link_path = runtime_dir / "checkpoints"
    target = models_dir.resolve()

    if link_path.exists() or _is_reparse_or_symlink(link_path):
        if _is_reparse_or_symlink(link_path):
            try:
                if link_path.resolve() == target:
                    return link_path
            except OSError:
                pass
            _remove_link(link_path)
        else:
            seed_checkpoints_dist(runtime_dir, models_dir)

    if sys.platform == "win32":
        proc = subprocess.run(
            ["cmd", "/c", "mklink", "/J", str(link_path), str(target)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
        if proc.returncode != 0:
            raise OSError(f"mklink /J failed ({proc.returncode}): {proc.stderr or proc.stdout}")
    else:
        os.symlink(str(target), str(link_path), target_is_directory=True)
    return link_path


def run_uv_sync(
    runtime_dir: Path,
    backend: str,
    *,
    progress_cb: ProgressCallback | None = None,
    cancel_event: threading.Event | None = None,
) -> None:
    """Run `uv sync --frozen --python 3.12 --extra <backend>` inside runtime_dir."""
    if backend not in ALLOWED_BACKENDS:
        raise ValueError(f"unsupported backend {backend!r}; expected one of {ALLOWED_BACKENDS}")
    uv_exe = find_uv_executable()
    if not uv_exe:
        raise FileNotFoundError("uv executable not found. Install uv from https://docs.astral.sh/uv/ first.")

    cmd = [uv_exe, "sync", "--frozen", "--python", "3.12", "--extra", backend]
    if progress_cb is not None:
        progress_cb(
            {
                "stage": "installing_venv",
                "progress": 0.45,
                "message": f"Running {' '.join(cmd)}",
            }
        )

    proc = subprocess.Popen(
        cmd,
        cwd=str(runtime_dir),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    )
    tail: list[str] = []
    try:
        assert proc.stdout is not None
        for line in proc.stdout:
            if cancel_event is not None and cancel_event.is_set():
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                raise DownloadCancelledError("uv sync cancelled by user.")
            cleaned = line.strip()
            if cleaned:
                tail.append(cleaned)
                if len(tail) > 20:
                    tail.pop(0)
                if progress_cb is not None:
                    progress_cb(
                        {
                            "stage": "installing_venv",
                            "progress": 0.65,
                            "message": cleaned[:200],
                        }
                    )
        rc = proc.wait()
        if rc != 0:
            raise RuntimeError(f"uv sync failed (exit {rc}): {' | '.join(tail[-5:])}")
    finally:
        if proc.poll() is None:
            proc.kill()


def setup_sammie_runtime(
    cfg: DaemonConfig,
    *,
    backend: str | None = None,
    archive_url: str = SAMMIE_ARCHIVE_URL,
    expected_size: int = SAMMIE_ARCHIVE_SIZE,
    expected_sha256: str = SAMMIE_ARCHIVE_SHA256,
    run_sync: bool = True,
    force_download: bool = False,
    progress_cb: ProgressCallback | None = None,
    cancel_event: threading.Event | None = None,
) -> dict[str, Any]:
    """Download, verify, extract Sammie-Roto-2 v2.5.1, link checkpoints, and sync venv."""
    chosen_backend = (backend or cfg.backend or detect_default_backend()).lower()
    if chosen_backend == "auto":
        chosen_backend = detect_default_backend()
    if chosen_backend not in ALLOWED_BACKENDS:
        raise ValueError(f"unsupported backend {chosen_backend!r}; expected one of {ALLOWED_BACKENDS}")

    cfg.runtime_dir.parent.mkdir(parents=True, exist_ok=True)
    cfg.models_dir.mkdir(parents=True, exist_ok=True)

    sammie_py = cfg.runtime_dir / "sammie" / "sammie.py"
    zip_path = cfg.runtime_dir.parent / "_sammie_roto_2_v2.5.1.zip"
    extracted_files = 0

    if force_download or not sammie_py.is_file():
        if progress_cb is not None:
            progress_cb(
                {
                    "stage": "downloading",
                    "progress": 0.02,
                    "message": "Downloading Sammie-Roto-2 v2.5.1 archive...",
                }
            )
        download_stream_to_file(
            url=archive_url,
            dest_path=zip_path,
            expected_size=expected_size,
            expected_sha256=expected_sha256,
            progress_cb=progress_cb,
            cancel_event=cancel_event,
            stage="downloading",
            label="Downloading Sammie-Roto-2 v2.5.1",
        )
        if progress_cb is not None:
            progress_cb(
                {
                    "stage": "extracting",
                    "progress": 0.30,
                    "message": "Extracting Sammie-Roto-2 v2.5.1...",
                }
            )
        extracted_files = safe_extract_zip(zip_path, cfg.runtime_dir, strip_prefix=SAMMIE_ARCHIVE_TOP_DIR)
        try:
            zip_path.unlink()
        except OSError:
            pass

    if cancel_event is not None and cancel_event.is_set():
        raise DownloadCancelledError("Setup cancelled by user.")

    if progress_cb is not None:
        progress_cb(
            {
                "stage": "linking",
                "progress": 0.40,
                "message": "Seeding checkpoints and linking models directory...",
            }
        )
    seeded_files = seed_checkpoints_dist(cfg.runtime_dir, cfg.models_dir)
    link_path = ensure_checkpoints_link(cfg.runtime_dir, cfg.models_dir)

    if run_sync:
        run_uv_sync(
            cfg.runtime_dir,
            chosen_backend,
            progress_cb=progress_cb,
            cancel_event=cancel_event,
        )

    cfg.set_backend(chosen_backend)
    ready = is_runtime_ready(cfg.runtime_dir)

    if progress_cb is not None:
        progress_cb(
            {
                "stage": "complete",
                "progress": 1.0,
                "message": "Sammie-Roto-2 v2.5.1 runtime ready." if ready else "Runtime files extracted (venv not synced).",
            }
        )

    return {
        "runtime_dir": str(cfg.runtime_dir),
        "models_dir": str(cfg.models_dir),
        "checkpoints_link": str(link_path),
        "backend": chosen_backend,
        "extracted_files": extracted_files,
        "seeded_files": seeded_files,
        "runtime_ready": ready,
    }
