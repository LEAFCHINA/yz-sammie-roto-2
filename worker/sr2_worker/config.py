"""Configuration, paths, atomic JSON I/O, logging, and runtime probing."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import logging
import os
import platform
import re
import subprocess
import sys
import threading
import time
from dataclasses import dataclass, field
from datetime import datetime, timezone
from logging.handlers import RotatingFileHandler
from pathlib import Path
from typing import Any

DEFAULT_NC_LICENSES: dict[str, bool] = {
    "s-lab-1.0": False,
    "cc-by-nc-4.0": False,
    "stability-community": False,
}

SESSION_ID_RE = re.compile(r"^[a-zA-Z0-9_-]{4,64}$")

DEFAULT_MUTEX_NAME = r"Local\BAE_SammieRoto2_Daemon_v1"
DEFAULT_IDLE_TIMEOUT = 3600


def utc_now_iso() -> str:
    """Return current UTC time as an RFC-3339 string with Z suffix."""
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def _has_populated_data_dir(path: Path) -> bool:
    """Return True if path looks like an initialized YZ Sammie roto 2 data dir."""
    return (path / "config.json").is_file() or (path / "models").is_dir() or (path / "runtime").is_dir()


def resolve_app_data_dir_under(bae_base: Path) -> Path:
    """Choose YZSammieRoto2, reusing legacy populated SammieRoto2 if present."""
    preferred = bae_base / "YZSammieRoto2"
    if _has_populated_data_dir(preferred):
        return preferred.resolve()
    legacy = bae_base / "SammieRoto2"
    if _has_populated_data_dir(legacy):
        return legacy.resolve()
    return preferred.resolve()


def default_base_dir() -> Path:
    """Return platform default persistent data dir (unified YZSammieRoto2 with legacy reuse)."""
    if sys.platform == "win32":
        local_app_data = os.environ.get("LOCALAPPDATA", "").strip()
        bae_base = (Path(local_app_data) if local_app_data else (Path.home() / "AppData" / "Local")) / "BAE"
        return resolve_app_data_dir_under(bae_base)
    if sys.platform == "darwin":
        return resolve_app_data_dir_under(Path.home() / "Library" / "Application Support" / "BAE")
    xdg = os.environ.get("XDG_DATA_HOME", "").strip()
    bae_base = (Path(xdg) if xdg else (Path.home() / ".local" / "share")) / "BAE"
    return resolve_app_data_dir_under(bae_base)


def resolve_base_dir(override: str | Path | None = None) -> Path:
    """Resolve the persistent runtime data directory (<base_dir>)."""
    if override:
        return Path(override).expanduser().resolve()
    for env_key in ("YZ_SR2_DATA_DIR", "SAMMIEROTO2_DATA_DIR"):
        env_val = os.environ.get(env_key, "").strip()
        if env_val:
            return Path(env_val).expanduser().resolve()
    return default_base_dir()


def sanitize_session_id(session_id: str) -> str:
    """Validate and return a safe session ID or raise ValueError."""
    if not isinstance(session_id, str) or not SESSION_ID_RE.match(session_id):
        raise ValueError(f"invalid session_id: {session_id!r}")
    return session_id


def read_json_file(path: Path, default: Any = None) -> Any:
    """Read UTF-8 JSON file, returning default if missing or unreadable."""
    try:
        with path.open("r", encoding="utf-8") as f:
            return json.load(f)
    except FileNotFoundError:
        return default
    except (OSError, json.JSONDecodeError):
        return default


def atomic_write_json(path: Path, data: Any) -> None:
    """Atomically write JSON to disk using a PID/thread-scoped temp file."""
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp_name = f"{path.name}.tmp.{os.getpid()}.{threading.get_ident()}"
    tmp_path = path.with_name(tmp_name)
    payload = json.dumps(data, ensure_ascii=False, indent=2)
    try:
        with tmp_path.open("w", encoding="utf-8", newline="\n") as f:
            f.write(payload)
            f.flush()
            try:
                os.fsync(f.fileno())
            except OSError:
                pass
        last_err: Exception | None = None
        for attempt in range(8):
            try:
                os.replace(tmp_path, path)
                return
            except PermissionError as exc:
                last_err = exc
                time.sleep(0.02 * (attempt + 1))
        if last_err is not None:
            raise last_err
    except Exception:
        try:
            if tmp_path.exists():
                tmp_path.unlink()
        except OSError:
            pass
        raise


def compute_backend_hash(package_dir: Path | None = None) -> str:
    """Compute a deterministic SHA-256 hash over sr2_worker/*.py."""
    pkg = package_dir or Path(__file__).resolve().parent
    h = hashlib.sha256()
    for py_file in sorted(pkg.glob("*.py"), key=lambda p: p.name):
        h.update(py_file.name.encode("utf-8"))
        h.update(b"\0")
        h.update(py_file.read_bytes())
        h.update(b"\0")
    return h.hexdigest()


def detect_default_backend() -> str:
    """Choose default uv extra backend for the current platform/GPU."""
    if sys.platform == "darwin":
        return "macos" if platform.machine().lower() in ("arm64", "aarch64") else "cpu"
    if sys.platform == "win32" or sys.platform.startswith("linux"):
        try:
            proc = subprocess.run(
                ["nvidia-smi", "--query-gpu=name,compute_cap", "--format=csv,noheader"],
                capture_output=True,
                text=True,
                timeout=3,
                check=False,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
            if proc.returncode == 0 and proc.stdout.strip():
                first = proc.stdout.strip().splitlines()[0]
                parts = [p.strip() for p in first.split(",")]
                if len(parts) >= 2:
                    try:
                        cap = float(parts[1])
                        if cap >= 7.5:
                            return "cu130"
                        return "cu126"
                    except ValueError:
                        return "cu130"
                return "cu130"
        except (OSError, subprocess.SubprocessError):
            pass
    return "cpu"


def get_venv_python(runtime_dir: Path) -> Path:
    """Return the expected Python executable inside <runtime_dir>/.venv."""
    if sys.platform == "win32":
        return runtime_dir / ".venv" / "Scripts" / "python.exe"
    return runtime_dir / ".venv" / "bin" / "python"


def is_runtime_ready(runtime_dir: Path) -> bool:
    """Return True when Sammie-Roto-2 sources and a usable Python env exist."""
    sammie_entry = runtime_dir / "sammie" / "sammie.py"
    if not sammie_entry.is_file():
        return False
    if get_venv_python(runtime_dir).is_file():
        return True
    return importlib.util.find_spec("torch") is not None


def detect_gpu_info(device_pref: str = "auto") -> dict[str, Any]:
    """Probe active device, GPU name, and VRAM without importing heavy models unnecessarily."""
    pref = (device_pref or "auto").lower()
    info: dict[str, Any] = {
        "device": "cpu",
        "gpu_name": "",
        "vram_free_mb": 0,
        "vram_total_mb": 0,
    }
    if pref == "cpu":
        return info

    # Prefer querying torch if already imported so we never slow down startup or allocate CUDA context.
    torch_mod = sys.modules.get("torch")
    if torch_mod is not None:
        try:
            if (pref in ("auto", "cuda")) and torch_mod.cuda.is_available():
                free_b, total_b = torch_mod.cuda.mem_get_info()
                info["device"] = "cuda"
                info["gpu_name"] = str(torch_mod.cuda.get_device_name(0))
                info["vram_free_mb"] = int(free_b // (1024 * 1024))
                info["vram_total_mb"] = int(total_b // (1024 * 1024))
                return info
            mps = getattr(torch_mod.backends, "mps", None)
            if (pref in ("auto", "mps")) and mps is not None and mps.is_available():
                info["device"] = "mps"
                info["gpu_name"] = "Apple Silicon MPS"
                return info
        except Exception:
            pass

    if pref in ("auto", "cuda"):
        try:
            proc = subprocess.run(
                [
                    "nvidia-smi",
                    "--query-gpu=name,memory.free,memory.total",
                    "--format=csv,noheader,nounits",
                ],
                capture_output=True,
                text=True,
                timeout=3,
                check=False,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
            if proc.returncode == 0 and proc.stdout.strip():
                parts = [p.strip() for p in proc.stdout.strip().splitlines()[0].split(",")]
                info["device"] = "cuda"
                info["gpu_name"] = parts[0]
                if len(parts) >= 3:
                    info["vram_free_mb"] = int(float(parts[1]))
                    info["vram_total_mb"] = int(float(parts[2]))
                return info
        except (OSError, ValueError, subprocess.SubprocessError):
            pass

    if pref in ("auto", "mps") and sys.platform == "darwin" and platform.machine().lower() in ("arm64", "aarch64"):
        info["device"] = "mps"
        info["gpu_name"] = "Apple Silicon MPS"
        return info

    return info


@dataclass
class DaemonConfig:
    """Resolved runtime paths and persistent user preferences."""

    base_dir: Path
    worker_dir: Path
    runtime_dir: Path
    models_dir: Path
    sessions_dir: Path
    state_file: Path
    lock_file: Path
    log_file: Path
    config_file: Path
    frames_cache_dir: Path = Path(".")
    exports_dir: Path = Path(".")
    mutex_name: str = DEFAULT_MUTEX_NAME
    backend: str = "cpu"
    device_pref: str = "auto"
    mock: bool = False
    strict_models: bool = False
    idle_timeout: int = DEFAULT_IDLE_TIMEOUT
    accepted_nc_licenses: dict[str, bool] = field(default_factory=lambda: dict(DEFAULT_NC_LICENSES))
    backend_hash: str = ""
    _lock: threading.RLock = field(default_factory=threading.RLock, init=False, repr=False)

    def ensure_dirs(self) -> None:
        """Create required base directories."""
        self.base_dir.mkdir(parents=True, exist_ok=True)
        self.models_dir.mkdir(parents=True, exist_ok=True)
        self.sessions_dir.mkdir(parents=True, exist_ok=True)
        self.frames_cache_dir.mkdir(parents=True, exist_ok=True)
        self.exports_dir.mkdir(parents=True, exist_ok=True)
        self.state_file.parent.mkdir(parents=True, exist_ok=True)
        self.lock_file.parent.mkdir(parents=True, exist_ok=True)

    def to_config_json(self) -> dict[str, Any]:
        return {
            "version": 1,
            "worker_dir": str(self.worker_dir),
            "runtime_dir": str(self.runtime_dir),
            "models_dir": str(self.models_dir),
            "sessions_dir": str(self.sessions_dir),
            "backend": self.backend,
            "accepted_nc_licenses": dict(self.accepted_nc_licenses),
        }

    def save(self) -> None:
        """Persist config.json atomically."""
        with self._lock:
            atomic_write_json(self.config_file, self.to_config_json())

    def get_accepted_licenses(self) -> dict[str, bool]:
        with self._lock:
            return dict(self.accepted_nc_licenses)

    def set_license_consent(self, license_ids: list[str], accepted: bool) -> dict[str, bool]:
        with self._lock:
            for lid in license_ids:
                if lid in self.accepted_nc_licenses or lid:
                    self.accepted_nc_licenses[str(lid)] = bool(accepted)
            self.save()
            return dict(self.accepted_nc_licenses)

    def set_backend(self, backend: str) -> None:
        with self._lock:
            self.backend = backend
            self.save()


def load_config(
    *,
    data_dir: str | Path | None = None,
    runtime_dir: str | Path | None = None,
    models_dir: str | Path | None = None,
    sessions_dir: str | Path | None = None,
    state_file: str | Path | None = None,
    lock_file: str | Path | None = None,
    mutex_name: str | None = None,
    device_pref: str = "auto",
    mock: bool = False,
    strict_models: bool = False,
    idle_timeout: int = DEFAULT_IDLE_TIMEOUT,
) -> DaemonConfig:
    """Load config.json with precedence: CLI arg > env var > config.json > default."""
    base_dir = resolve_base_dir(data_dir)
    config_file = base_dir / "config.json"
    raw = read_json_file(config_file, default={})
    if not isinstance(raw, dict):
        raw = {}

    default_worker_dir = Path(__file__).resolve().parent.parent
    env_worker = os.environ.get("YZ_SR2_WORKER_DIR", "").strip()
    if env_worker:
        resolved_worker = Path(env_worker).expanduser().resolve()
    elif raw.get("worker_dir"):
        resolved_worker = Path(str(raw["worker_dir"])).expanduser().resolve()
    else:
        resolved_worker = default_worker_dir

    def _pick_dir(cli_val: str | Path | None, env_key: str, cfg_key: str, default_path: Path) -> Path:
        if cli_val:
            return Path(cli_val).expanduser().resolve()
        env_val = os.environ.get(env_key, "").strip()
        if env_val:
            return Path(env_val).expanduser().resolve()
        cfg_val = raw.get(cfg_key)
        if cfg_val:
            return Path(str(cfg_val)).expanduser().resolve()
        return default_path.resolve()

    resolved_runtime = _pick_dir(runtime_dir, "YZ_SR2_RUNTIME_DIR", "runtime_dir", base_dir / "runtime" / "Sammie-Roto-2")
    resolved_models = _pick_dir(models_dir, "YZ_SR2_MODELS_DIR", "models_dir", base_dir / "models")
    resolved_sessions = _pick_dir(sessions_dir, "YZ_SR2_SESSIONS_DIR", "sessions_dir", base_dir / "sessions")

    resolved_state = Path(state_file).expanduser().resolve() if state_file else (base_dir / "daemon.json")
    resolved_lock = Path(lock_file).expanduser().resolve() if lock_file else (base_dir / "daemon.lock")
    log_file = base_dir / "daemon.log"

    accepted = dict(DEFAULT_NC_LICENSES)
    raw_accepted = raw.get("accepted_nc_licenses")
    if isinstance(raw_accepted, dict):
        for k, v in raw_accepted.items():
            accepted[str(k)] = bool(v)

    backend = str(raw.get("backend") or detect_default_backend())

    cfg = DaemonConfig(
        base_dir=base_dir,
        worker_dir=resolved_worker,
        runtime_dir=resolved_runtime,
        models_dir=resolved_models,
        sessions_dir=resolved_sessions,
        state_file=resolved_state,
        lock_file=resolved_lock,
        log_file=log_file,
        config_file=config_file,
        frames_cache_dir=(base_dir / "frames_cache").resolve(),
        exports_dir=(base_dir / "exports").resolve(),
        mutex_name=mutex_name or DEFAULT_MUTEX_NAME,
        backend=backend,
        device_pref=device_pref or "auto",
        mock=bool(mock),
        strict_models=bool(strict_models),
        idle_timeout=int(idle_timeout),
        accepted_nc_licenses=accepted,
        backend_hash=compute_backend_hash(),
    )
    return cfg


def configure_logging(log_file: Path, level: int = logging.INFO) -> logging.Logger:
    """Configure daemon file logger (rotating UTF-8) without crashing under pythonw."""
    log_file.parent.mkdir(parents=True, exist_ok=True)
    logger = logging.getLogger("sr2_worker")
    logger.setLevel(level)
    logger.propagate = False
    for existing in list(logger.handlers):
        logger.removeHandler(existing)
        try:
            existing.close()
        except Exception:
            pass
    handler = RotatingFileHandler(
        log_file,
        maxBytes=5 * 1024 * 1024,
        backupCount=3,
        encoding="utf-8",
    )
    handler.setFormatter(logging.Formatter("%(asctime)s [%(levelname)s] %(threadName)s %(name)s: %(message)s"))
    logger.addHandler(handler)
    return logger
