"""Persistent local HTTP daemon, single-instance lock, job manager, and REST API."""

from __future__ import annotations

import argparse
import ctypes
import hmac
import json
import logging
import mimetypes
import os
import secrets
import signal
import socketserver
import subprocess
import sys
import threading
import time
import urllib.parse
from dataclasses import dataclass, field
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any, Callable

from . import SAMMIE_VERSION, SERVICE_NAME, VERSION
from .bootstrap import setup_sammie_runtime
from .config import (
    DEFAULT_IDLE_TIMEOUT,
    DaemonConfig,
    atomic_write_json,
    configure_logging,
    detect_gpu_info,
    is_runtime_ready,
    load_config,
    read_json_file,
    sanitize_session_id,
    utc_now_iso,
)
from .models import (
    DownloadCancelledError,
    ModelError,
    delete_model,
    download_models,
    list_models,
)
from .sammie_adapter import JobCancelledError, SammieAdapter
from .session import SessionStore, browse_native_path

logger = logging.getLogger("sr2_worker.server")


# ---------------------------------------------------------------------------
# Single-instance lock (Win32 named mutex / POSIX flock)
# ---------------------------------------------------------------------------


class SingleInstanceLock:
    """Guarantees only one daemon process owns a given mutex/lock file."""

    def __init__(self, mutex_name: str, lock_file: Path) -> None:
        self.mutex_name = mutex_name
        self.lock_file = lock_file
        self._handle: Any = None
        self._fd: int | None = None

    def acquire(self) -> bool:
        if sys.platform == "win32":
            kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
            kernel32.CreateMutexW.argtypes = [ctypes.c_void_p, ctypes.c_bool, ctypes.c_wchar_p]
            kernel32.CreateMutexW.restype = ctypes.c_void_p
            ctypes.set_last_error(0)
            handle = kernel32.CreateMutexW(None, False, self.mutex_name)
            err = ctypes.get_last_error()
            if not handle:
                return False
            if err == 183:  # ERROR_ALREADY_EXISTS
                kernel32.CloseHandle(handle)
                return False
            self._handle = handle
            return True

        import fcntl

        self.lock_file.parent.mkdir(parents=True, exist_ok=True)
        fd = os.open(str(self.lock_file), os.O_CREAT | os.O_RDWR, 0o600)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            os.close(fd)
            return False
        self._fd = fd
        return True

    def release(self) -> None:
        if sys.platform == "win32" and self._handle:
            try:
                kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
                kernel32.CloseHandle(self._handle)
            except Exception:
                pass
            self._handle = None
        elif self._fd is not None:
            try:
                import fcntl

                fcntl.flock(self._fd, fcntl.LOCK_UN)
                os.close(self._fd)
            except OSError:
                pass
            self._fd = None


def _focus_host_window() -> bool:
    """Best-effort OS window focus switch back to BAE (or After Effects)."""
    try:
        if sys.platform == "win32":
            from ctypes import wintypes

            user32 = ctypes.WinDLL("user32", use_last_error=True)
            kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

            WNDENUMPROC = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
            user32.EnumWindows.argtypes = [WNDENUMPROC, wintypes.LPARAM]
            user32.EnumWindows.restype = wintypes.BOOL
            user32.IsWindowVisible.argtypes = [wintypes.HWND]
            user32.IsWindowVisible.restype = wintypes.BOOL
            user32.IsIconic.argtypes = [wintypes.HWND]
            user32.IsIconic.restype = wintypes.BOOL
            user32.GetWindowTextLengthW.argtypes = [wintypes.HWND]
            user32.GetWindowTextLengthW.restype = ctypes.c_int
            user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
            user32.GetWindowTextW.restype = ctypes.c_int
            user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
            user32.GetWindowThreadProcessId.restype = wintypes.DWORD
            user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
            user32.ShowWindow.restype = wintypes.BOOL
            user32.SetForegroundWindow.argtypes = [wintypes.HWND]
            user32.SetForegroundWindow.restype = wintypes.BOOL

            kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
            kernel32.OpenProcess.restype = wintypes.HANDLE
            kernel32.QueryFullProcessImageNameW.argtypes = [
                wintypes.HANDLE,
                wintypes.DWORD,
                wintypes.LPWSTR,
                ctypes.POINTER(wintypes.DWORD),
            ]
            kernel32.QueryFullProcessImageNameW.restype = wintypes.BOOL
            kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
            kernel32.CloseHandle.restype = wintypes.BOOL

            PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
            SW_RESTORE = 9

            matches: list[tuple[int, int]] = []  # (priority, hwnd)

            def _enum_cb(hwnd: int, _lparam: int) -> bool:
                if not user32.IsWindowVisible(hwnd):
                    return True
                pid = wintypes.DWORD(0)
                user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
                exe_name = ""
                if pid.value:
                    proc_h = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid.value)
                    if proc_h:
                        try:
                            buf_len = wintypes.DWORD(512)
                            buf = ctypes.create_unicode_buffer(512)
                            if kernel32.QueryFullProcessImageNameW(proc_h, 0, buf, ctypes.byref(buf_len)):
                                exe_name = os.path.basename(buf.value).lower()
                        finally:
                            kernel32.CloseHandle(proc_h)
                if exe_name == "bae.exe":
                    matches.append((0, int(hwnd)))
                    return True
                if exe_name == "afterfx.exe":
                    matches.append((1, int(hwnd)))
                    return True
                title_len = user32.GetWindowTextLengthW(hwnd)
                if title_len > 0:
                    tbuf = ctypes.create_unicode_buffer(title_len + 1)
                    user32.GetWindowTextW(hwnd, tbuf, title_len + 1)
                    tl = tbuf.value.lower()
                    if "bettereffects" in tl:
                        matches.append((2, int(hwnd)))
                    elif "after effects" in tl:
                        matches.append((3, int(hwnd)))
                return True

            user32.EnumWindows(WNDENUMPROC(_enum_cb), 0)
            if not matches:
                return False
            matches.sort(key=lambda item: item[0])
            hwnd = matches[0][1]
            if user32.IsIconic(hwnd):
                user32.ShowWindow(hwnd, SW_RESTORE)
            user32.SetForegroundWindow(hwnd)
            return True

        if sys.platform == "darwin":
            proc = subprocess.run(
                ["osascript", "-e", 'tell application "BAE" to activate'],
                capture_output=True,
                timeout=2,
                check=False,
            )
            return proc.returncode == 0
    except Exception as exc:
        logger.debug("Best-effort host window focus skipped: %s", exc)
    return False


# ---------------------------------------------------------------------------
# Async Job Manager
# ---------------------------------------------------------------------------


@dataclass
class JobRecord:
    id: str
    kind: str
    session_id: str | None
    status: str = "queued"
    stage: str = "queued"
    progress: float = 0.0
    message: str = ""
    downloaded_bytes: int = 0
    total_bytes: int = 0
    speed_bps: int = 0
    eta_sec: int = 0
    current_frame: int = 0
    total_frames: int = 0
    preview_ready: bool = False
    error: str | None = None
    result: Any = None
    started_at: str = field(default_factory=utc_now_iso)
    finished_at: str | None = None
    cancel_event: threading.Event = field(default_factory=threading.Event, repr=False)

    def to_dict(self) -> dict[str, Any]:
        return {
            "id": self.id,
            "kind": self.kind,
            "session_id": self.session_id,
            "status": self.status,
            "stage": self.stage,
            "progress": round(float(self.progress), 4),
            "message": self.message,
            "downloaded_bytes": int(self.downloaded_bytes),
            "total_bytes": int(self.total_bytes),
            "speed_bps": int(self.speed_bps),
            "eta_sec": int(self.eta_sec),
            "current_frame": int(self.current_frame),
            "total_frames": int(self.total_frames),
            "preview_ready": bool(self.preview_ready),
            "error": self.error,
            "result": self.result,
            "started_at": self.started_at,
            "finished_at": self.finished_at,
        }


class JobManager:
    """Tracks background jobs, progress updates, and cooperative cancellation."""

    def __init__(self, on_activity: Callable[[], None]) -> None:
        self._lock = threading.RLock()
        self._jobs: dict[str, JobRecord] = {}
        self._on_activity = on_activity

    def submit(
        self,
        kind: str,
        session_id: str | None,
        worker_fn: Callable[[Callable[[dict[str, Any]], None], threading.Event], Any],
    ) -> dict[str, Any]:
        job_id = f"job-{secrets.token_hex(8)}"
        rec = JobRecord(id=job_id, kind=kind, session_id=session_id, status="running", stage="starting")
        with self._lock:
            self._jobs[job_id] = rec
            # Retain latest 200 jobs to bound memory on long daemon lifetimes.
            if len(self._jobs) > 200:
                finished = [k for k, v in self._jobs.items() if v.status != "running"]
                for k in finished[: len(self._jobs) - 200]:
                    self._jobs.pop(k, None)

        def _update(patch: dict[str, Any]) -> None:
            self._on_activity()
            with self._lock:
                for key in ("stage", "progress", "message", "downloaded_bytes", "total_bytes", "speed_bps", "eta_sec", "current_frame", "total_frames", "preview_ready"):
                    if key in patch and patch[key] is not None:
                        setattr(rec, key, patch[key])

        def _runner() -> None:
            try:
                result = worker_fn(_update, rec.cancel_event)
                with self._lock:
                    if rec.cancel_event.is_set():
                        rec.status = "cancelled"
                        rec.stage = "cancelled"
                    else:
                        rec.status = "completed"
                        rec.stage = "complete"
                        rec.progress = 1.0
                        rec.result = result
                    rec.finished_at = utc_now_iso()
            except (JobCancelledError, DownloadCancelledError) as exc:
                with self._lock:
                    rec.status = "cancelled"
                    rec.stage = "cancelled"
                    rec.message = str(exc) or "Cancelled"
                    rec.finished_at = utc_now_iso()
            except Exception as exc:
                logger.exception("Job %s (%s) failed: %s", job_id, kind, exc)
                with self._lock:
                    rec.status = "failed"
                    rec.stage = "failed"
                    rec.error = str(exc)
                    rec.message = str(exc)
                    rec.finished_at = utc_now_iso()
            finally:
                self._on_activity()

        t = threading.Thread(target=_runner, name=f"sr2-{job_id}", daemon=True)
        t.start()
        return rec.to_dict()

    def get(self, job_id: str) -> dict[str, Any] | None:
        with self._lock:
            rec = self._jobs.get(job_id)
            return rec.to_dict() if rec is not None else None

    def list(self, session_id: str | None = None) -> list[dict[str, Any]]:
        with self._lock:
            items = [v.to_dict() for v in self._jobs.values() if session_id is None or v.session_id == session_id]
        items.sort(key=lambda d: d["started_at"], reverse=True)
        return items

    def active_for_session(self, session_id: str) -> dict[str, Any] | None:
        with self._lock:
            for rec in self._jobs.values():
                if rec.session_id == session_id and rec.status == "running":
                    return rec.to_dict()
        return None

    def active_for_session_kind(self, session_id: str, kind: str) -> dict[str, Any] | None:
        with self._lock:
            for rec in self._jobs.values():
                if rec.session_id == session_id and rec.kind == kind and rec.status == "running":
                    return rec.to_dict()
        return None

    def active_any(self) -> tuple[bool, str | None]:
        with self._lock:
            for rec in self._jobs.values():
                if rec.status == "running":
                    return True, rec.id
        return False, None

    def cancel(self, job_id: str) -> bool:
        with self._lock:
            rec = self._jobs.get(job_id)
            if rec is None:
                return False
            rec.cancel_event.set()
            if rec.status == "running":
                rec.stage = "cancelling"
            return True


# ---------------------------------------------------------------------------
# Daemon Runtime State & HTTP Handler
# ---------------------------------------------------------------------------


class DaemonApp:
    """Shared state backing ThreadingHTTPServer."""

    def __init__(self, cfg: DaemonConfig, port: int = 0) -> None:
        self.cfg = cfg
        self.cfg.ensure_dirs()
        self.token = secrets.token_hex(16)
        self.started_at = utc_now_iso()
        self.last_activity = time.monotonic()
        self._activity_lock = threading.Lock()
        self.stop_event = threading.Event()
        self.store = SessionStore(cfg.sessions_dir, cfg.frames_cache_dir, cfg.exports_dir)
        self.adapter = SammieAdapter(cfg, self.store)
        self.jobs = JobManager(self.touch)
        self.static_dir = (cfg.worker_dir / "sr2_worker" / "static").resolve()
        if not self.static_dir.is_dir():
            self.static_dir = (Path(__file__).resolve().parent / "static").resolve()
        self.server = _DaemonHTTPServer(("127.0.0.1", int(port)), _RequestHandler, self)
        self.port = int(self.server.server_address[1])

    def touch(self) -> None:
        with self._activity_lock:
            self.last_activity = time.monotonic()

    def idle_seconds(self) -> float:
        with self._activity_lock:
            return time.monotonic() - self.last_activity

    def verify_token(self, presented: str | None) -> bool:
        if not presented:
            return False
        return hmac.compare_digest(presented.encode("utf-8"), self.token.encode("utf-8"))

    def write_daemon_json(self) -> None:
        payload = {
            "version": 1,
            "pid": os.getpid(),
            "host": "127.0.0.1",
            "port": self.port,
            "token": self.token,
            "started_at": self.started_at,
            "worker_dir": str(self.cfg.worker_dir),
            "runtime_dir": str(self.cfg.runtime_dir),
            "models_dir": str(self.cfg.models_dir),
            "sessions_dir": str(self.cfg.sessions_dir),
            "backend": self.cfg.backend,
            "backend_hash": self.cfg.backend_hash,
            "mock": self.cfg.mock,
        }
        atomic_write_json(self.cfg.state_file, payload)

    def remove_daemon_json_if_owned(self) -> None:
        raw = read_json_file(self.cfg.state_file, default=None)
        if isinstance(raw, dict) and int(raw.get("pid", -1)) == os.getpid():
            try:
                self.cfg.state_file.unlink()
            except OSError:
                pass

    def request_shutdown(self) -> None:
        if self.stop_event.is_set():
            return
        self.stop_event.set()
        threading.Thread(target=self.server.shutdown, name="sr2-shutdown", daemon=True).start()


class _DaemonHTTPServer(ThreadingHTTPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self, server_address: tuple[str, int], handler_cls: type[BaseHTTPRequestHandler], app: DaemonApp) -> None:
        self.app = app
        super().__init__(server_address, handler_cls)

    def server_bind(self) -> None:
        # Skip HTTPServer.server_bind()'s socket.getfqdn() call, which stalls on macOS reverse DNS.
        socketserver.TCPServer.server_bind(self)
        host, port = self.server_address[:2]
        self.server_name = str(host)
        self.server_port = int(port)


class _RequestHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
        logger.debug("%s - %s", self.address_string(), format % args)

    @property
    def app(self) -> DaemonApp:
        return self.server.app  # type: ignore[attr-defined]

    def _send_bytes(self, status: int, body: bytes, content_type: str, extra_headers: dict[str, str] | None = None) -> None:
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.send_header("X-Content-Type-Options", "nosniff")
        if extra_headers:
            for k, v in extra_headers.items():
                self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)

    def _send_json(self, status: int, payload: dict[str, Any]) -> None:
        raw = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self._send_bytes(status, raw, "application/json; charset=utf-8", {"Cache-Control": "no-store"})

    def _send_error_json(self, status: int, message: str, code: str | None = None, extra: dict[str, Any] | None = None) -> None:
        body: dict[str, Any] = {"ok": False, "error": str(message)}
        if code:
            body["code"] = code
        if extra:
            body.update(extra)
        self._send_json(status, body)

    def _read_json_body(self) -> dict[str, Any]:
        length_hdr = self.headers.get("Content-Length", "0").strip()
        try:
            length = int(length_hdr)
        except ValueError:
            raise ValueError("invalid Content-Length header")
        if length <= 0:
            return {}
        if length > 4 * 1024 * 1024:
            raise ValueError("request body too large")
        raw = self.rfile.read(length)
        if not raw:
            return {}
        data = json.loads(raw.decode("utf-8"))
        if not isinstance(data, dict):
            raise ValueError("JSON request body must be an object")
        return data

    def _presented_token(self, query: dict[str, list[str]]) -> str | None:
        hdr = self.headers.get("X-YZSR-Token")
        if hdr:
            return hdr.strip()
        vals = query.get("token")
        if vals:
            return vals[0].strip()
        return None

    def _require_auth(self, query: dict[str, list[str]]) -> bool:
        if not self.app.verify_token(self._presented_token(query)):
            self._send_error_json(HTTPStatus.UNAUTHORIZED, "unauthorized", code="unauthorized")
            return False
        return True

    def _serve_static(self, relpath: str) -> None:
        root = self.app.static_dir.resolve()
        if not relpath or relpath == "/":
            relpath = "index.html"
        cleaned = urllib.parse.unquote(relpath).lstrip("/")
        if "\x00" in cleaned:
            self._send_error_json(HTTPStatus.NOT_FOUND, "not found")
            return
        candidate = (root / cleaned).resolve()
        if root != candidate and root not in candidate.parents:
            self._send_error_json(HTTPStatus.NOT_FOUND, "not found")
            return
        if not candidate.is_file():
            self._send_error_json(HTTPStatus.NOT_FOUND, "not found")
            return
        mime, _ = mimetypes.guess_type(str(candidate))
        if candidate.suffix.lower() == ".js":
            mime = "application/javascript; charset=utf-8"
        elif candidate.suffix.lower() == ".css":
            mime = "text/css; charset=utf-8"
        elif candidate.suffix.lower() == ".html":
            mime = "text/html; charset=utf-8"
        elif candidate.suffix.lower() == ".svg":
            mime = "image/svg+xml"
        elif not mime:
            mime = "application/octet-stream"
        self._send_bytes(HTTPStatus.OK, candidate.read_bytes(), mime, {"Cache-Control": "no-cache"})

    def _session_snapshot(self, sid: str) -> dict[str, Any]:
        return {
            "ok": True,
            "session": self.app.store.read_state(sid),
            "points": self.app.store.read_points(sid),
            "host_context": self.app.store.read_host_context(sid),
            "active_job": self.app.jobs.active_for_session(sid),
        }

    # ------------------------------------------------------------------
    # GET routes
    # ------------------------------------------------------------------

    def do_GET(self) -> None:  # noqa: N802
        self.app.touch()
        parsed = urllib.parse.urlsplit(self.path)
        path = parsed.path
        query = urllib.parse.parse_qs(parsed.query)

        try:
            if path in ("/studio", "/studio/"):
                self._serve_static("index.html")
                return
            if path.startswith("/studio/"):
                self._serve_static(path[len("/studio/") :])
                return
            if path.startswith("/static/"):
                self._serve_static(path[len("/static/") :])
                return

            if path == "/health":
                gpu = detect_gpu_info(self.app.cfg.device_pref)
                busy, active_id = self.app.jobs.active_any()
                payload: dict[str, Any] = {
                    "ok": True,
                    "service": SERVICE_NAME,
                    "version": VERSION,
                    "sammie_version": SAMMIE_VERSION,
                    "pid": os.getpid(),
                    "runtime_ready": bool(self.app.cfg.mock or is_runtime_ready(self.app.cfg.runtime_dir)),
                    "mock": self.app.cfg.mock,
                    "device": gpu["device"],
                    "cuda_available": bool(gpu["device"] == "cuda"),
                    "gpu_name": gpu["gpu_name"],
                    "vram_free_mb": gpu["vram_free_mb"],
                    "vram_total_mb": gpu["vram_total_mb"],
                    "busy": busy,
                    "active_job_id": active_id,
                }
                if self.app.verify_token(self._presented_token(query)):
                    payload["models_dir"] = str(self.app.cfg.models_dir)
                    payload["sessions_dir"] = str(self.app.cfg.sessions_dir)
                    payload["runtime_dir"] = str(self.app.cfg.runtime_dir)
                    payload["backend"] = self.app.cfg.backend
                    payload["backend_hash"] = self.app.cfg.backend_hash
                self._send_json(HTTPStatus.OK, payload)
                return

            if not self._require_auth(query):
                return

            if path == "/api/sessions":
                self._send_json(HTTPStatus.OK, {"ok": True, "sessions": self.app.store.list_sessions()})
                return

            if path == "/api/session/state":
                sid = sanitize_session_id((query.get("session_id") or [""])[0])
                self._send_json(HTTPStatus.OK, self._session_snapshot(sid))
                return

            if path == "/api/session/frame":
                sid = sanitize_session_id((query.get("session_id") or [""])[0])
                frame = int((query.get("frame") or ["0"])[0])
                view = str((query.get("view") or ["seg_edit"])[0])
                object_id = int((query.get("object_id") or ["-1"])[0])
                show_masks = str((query.get("show_masks") or ["1"])[0]) not in ("0", "false", "False")
                show_outlines = str((query.get("show_outlines") or ["1"])[0]) not in ("0", "false", "False")
                max_dim = int((query.get("max_dim") or ["0"])[0])
                png_bytes = self.app.store.render_frame_png(
                    sid,
                    frame,
                    view=view,
                    object_id=object_id,
                    show_masks=show_masks,
                    show_outlines=show_outlines,
                    max_dim=max_dim,
                )
                self._send_bytes(HTTPStatus.OK, png_bytes, "image/png", {"Cache-Control": "no-store"})
                return

            if path == "/api/models":
                self._send_json(HTTPStatus.OK, list_models(self.app.cfg))
                return

            if path == "/api/job":
                job_id = str((query.get("id") or [""])[0]).strip()
                if not job_id:
                    self._send_error_json(HTTPStatus.BAD_REQUEST, "missing id query parameter")
                    return
                job = self.app.jobs.get(job_id)
                if job is None:
                    self._send_error_json(HTTPStatus.NOT_FOUND, f"job not found: {job_id}")
                    return
                self._send_json(HTTPStatus.OK, {"ok": True, "job": job})
                return

            if path == "/api/jobs":
                sid_raw = (query.get("session_id") or [""])[0].strip()
                sid = sanitize_session_id(sid_raw) if sid_raw else None
                self._send_json(HTTPStatus.OK, {"ok": True, "jobs": self.app.jobs.list(sid)})
                return

            self._send_error_json(HTTPStatus.NOT_FOUND, f"unknown route: {path}")
        except FileNotFoundError as exc:
            self._send_error_json(HTTPStatus.NOT_FOUND, str(exc), code="not_found")
        except ModelError as exc:
            self._send_error_json(exc.status, exc.message, code=exc.code, extra=exc.extra)
        except ValueError as exc:
            self._send_error_json(HTTPStatus.BAD_REQUEST, str(exc), code="bad_request")
        except Exception as exc:
            logger.exception("Unhandled GET error on %s: %s", path, exc)
            self._send_error_json(HTTPStatus.INTERNAL_SERVER_ERROR, str(exc), code="internal_error")

    # ------------------------------------------------------------------
    # POST routes
    # ------------------------------------------------------------------

    def do_POST(self) -> None:  # noqa: N802
        self.app.touch()
        parsed = urllib.parse.urlsplit(self.path)
        path = parsed.path
        query = urllib.parse.parse_qs(parsed.query)

        if not self._require_auth(query):
            return

        try:
            body = self._read_json_body()

            if path == "/api/heartbeat":
                self._send_json(HTTPStatus.OK, {"ok": True})
                return

            if path == "/shutdown":
                self._send_json(HTTPStatus.OK, {"ok": True})
                self.app.request_shutdown()
                return

            if path == "/api/session/browse_file":
                res = browse_native_path(mode=str(body.get("mode") or "file"), title=str(body.get("title") or "Select footage"))
                self._send_json(HTTPStatus.OK, res)
                return

            if path == "/api/session/attach":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                raw_hc = body.get("host_context") if isinstance(body.get("host_context"), dict) else {}
                hc: dict[str, Any] = dict(raw_hc)
                for storage_key in ("project_path", "project_dir", "storage_dir", "storage_mode", "default_export_dir"):
                    if storage_key in body and body[storage_key] is not None:
                        hc[storage_key] = body[storage_key]
                self.app.store.attach(sid, hc if hc else None)
                self._send_json(HTTPStatus.OK, self._session_snapshot(sid))
                return

            if path == "/api/session/apply_and_return":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                self.app.store.attach(sid)
                state = self.app.store.read_state(sid)
                self.app.store.refresh_status_flags(sid, state)
                st = state.get("status", {})
                has_outputs = bool(st.get("has_masks") or st.get("has_matting") or st.get("has_removal"))
                saved = self.app.store.save_state(sid, state, bump_revision=has_outputs)
                should_focus = bool(body.get("focus_host", True))
                focused = _focus_host_window() if should_focus else False
                self._send_json(
                    HTTPStatus.OK,
                    {
                        "ok": True,
                        "session_id": sid,
                        "revision": int(saved.get("revision", 0)),
                        "storage_mode": str(saved.get("storage_mode") or "temp"),
                        "storage_dir": str(saved.get("storage_dir") or str(self.app.store.session_dir(sid))),
                        "focused_host": bool(focused),
                    },
                )
                return

            if path == "/api/session/load":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                source_path = str(body.get("source_path") or "")
                use_trim = bool(body.get("use_layer_trim", True))
                start_f = int(body["start_frame"]) if body.get("start_frame") is not None else None
                end_f = int(body["end_frame"]) if body.get("end_frame") is not None else None
                force = bool(body.get("force_reload", False))
                if not force:
                    existing_load = self.app.jobs.active_for_session_kind(sid, "load")
                    if existing_load is not None:
                        self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": existing_load})
                        return
                job = self.app.jobs.submit(
                    "load",
                    sid,
                    lambda cb, cancel: self.app.adapter.load_source(
                        sid,
                        source_path,
                        use_layer_trim=use_trim,
                        start_frame=start_f,
                        end_frame=end_f,
                        force_reload=force,
                        progress_cb=cb,
                        cancel_event=cancel,
                    ),
                )
                self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": job})
                return

            if path == "/api/session/points/add":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                state = self.app.store.read_state(sid)
                sam_model = str(state.get("sam_model", "Base"))
                from .models import SAM_MODEL_KEYS, check_models_downloaded

                check_models_downloaded(self.app.cfg, SAM_MODEL_KEYS.get(sam_model, ["Base"]))
                frame = int(body.get("frame", 0))
                object_id = int(body.get("object_id", 0))
                positive = bool(body.get("positive", True))
                x = float(body.get("x", 0))
                y = float(body.get("y", 0))
                pt, points, objects, rev = self.app.store.add_point(sid, frame, object_id, positive, x, y)
                try:
                    self.app.adapter.segment_point_preview(sid, frame, object_id)
                    rev = int(self.app.store.read_state(sid).get("revision", rev))
                except ModelError:
                    raise
                except Exception as exc:
                    logger.warning("Instant point mask preview skipped: %s", exc)
                self._send_json(
                    HTTPStatus.OK,
                    {"ok": True, "point": pt, "points": points, "objects": objects, "revision": rev},
                )
                return

            if path == "/api/session/points/remove":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                points, objects, rev = self.app.store.remove_point(
                    sid,
                    int(body.get("frame", 0)),
                    int(body.get("object_id", 0)),
                    float(body.get("x", 0)),
                    float(body.get("y", 0)),
                )
                self._send_json(HTTPStatus.OK, {"ok": True, "points": points, "objects": objects, "revision": rev})
                return

            if path == "/api/session/points/undo":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                removed, points, objects, rev = self.app.store.undo_point(sid)
                self._send_json(
                    HTTPStatus.OK,
                    {"ok": True, "removed": removed, "points": points, "objects": objects, "revision": rev},
                )
                return

            if path == "/api/session/points/clear":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                points, objects, rev = self.app.store.clear_points(
                    sid,
                    str(body.get("scope") or "all"),
                    int(body.get("frame", 0)),
                    int(body.get("object_id", 0)),
                )
                self._send_json(HTTPStatus.OK, {"ok": True, "points": points, "objects": objects, "revision": rev})
                return

            if path == "/api/session/objects/rename":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                objects, rev = self.app.store.rename_object(
                    sid,
                    int(body.get("object_id", 0)),
                    str(body.get("name") or ""),
                )
                self._send_json(HTTPStatus.OK, {"ok": True, "objects": objects, "revision": rev})
                return

            if path == "/api/session/settings":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                updated = self.app.store.update_settings(sid, body)
                self._send_json(HTTPStatus.OK, {"ok": True, "session": updated})
                return

            if path == "/api/session/cleanup/apply":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                job = self.app.jobs.submit(
                    "cleanup",
                    sid,
                    lambda cb, cancel: self.app.adapter.apply_cleanup(sid, progress_cb=cb, cancel_event=cancel),
                )
                self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": job})
                return

            if path == "/api/session/track":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                state = self.app.store.read_state(sid)
                sam_model = str(body.get("sam_model") or state.get("sam_model", "Base"))
                from .models import SAM_MODEL_KEYS, check_models_downloaded

                if sam_model not in SAM_MODEL_KEYS:
                    raise ValueError(f"unsupported sam_model: {sam_model!r}")
                check_models_downloaded(self.app.cfg, SAM_MODEL_KEYS[sam_model])
                direction = str(body.get("direction") or "full")
                current_frame = int(body.get("current_frame", 0))
                job = self.app.jobs.submit(
                    "track",
                    sid,
                    lambda cb, cancel: self.app.adapter.run_track(
                        sid,
                        direction=direction,
                        current_frame=current_frame,
                        sam_model=sam_model,
                        progress_cb=cb,
                        cancel_event=cancel,
                    ),
                )
                self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": job})
                return

            if path == "/api/session/tracking/clear":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                updated = self.app.adapter.clear_tracking(sid, keep_points=bool(body.get("keep_points", True)))
                self._send_json(HTTPStatus.OK, {"ok": True, "session": updated})
                return

            if path == "/api/session/dedupe":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                sensitivity = float(body.get("sensitivity", 1.0))
                job = self.app.jobs.submit(
                    "dedupe",
                    sid,
                    lambda cb, cancel: self.app.adapter.run_dedupe(
                        sid, sensitivity=sensitivity, progress_cb=cb, cancel_event=cancel
                    ),
                )
                self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": job})
                return

            if path == "/api/session/dedupe/undo":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                updated = self.app.adapter.undo_dedupe(sid)
                self._send_json(HTTPStatus.OK, {"ok": True, "session": updated})
                return

            if path == "/api/session/matting":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                matting_model = str(body.get("matting_model") or "MatAnyone2")
                accept_nc = bool(body.get("accept_nc_license", False))
                from .models import MATTING_MODEL_KEYS, check_license_consent, check_models_downloaded

                if matting_model not in MATTING_MODEL_KEYS:
                    raise ValueError(f"unsupported matting_model: {matting_model!r}")
                check_license_consent(self.app.cfg, MATTING_MODEL_KEYS[matting_model], accept_inline=accept_nc)
                check_models_downloaded(self.app.cfg, MATTING_MODEL_KEYS[matting_model])
                combined = bool(body.get("combined", False))
                res = int(body.get("res", 1080))
                overlap = int(body.get("overlap", 2))
                chunk = int(body.get("chunk", 16))
                job = self.app.jobs.submit(
                    "matting",
                    sid,
                    lambda cb, cancel: self.app.adapter.run_matting(
                        sid,
                        matting_model=matting_model,
                        combined=combined,
                        res=res,
                        overlap=overlap,
                        chunk=chunk,
                        accept_nc_license=accept_nc,
                        progress_cb=cb,
                        cancel_event=cancel,
                    ),
                )
                self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": job})
                return

            if path == "/api/session/matting/clear":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                updated = self.app.store.clear_subdir(sid, ("matting", "matting_clean"), {"is_matted": False})
                self._send_json(HTTPStatus.OK, {"ok": True, "session": updated})
                return

            if path == "/api/session/removal":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                removal_method = str(body.get("removal_method") or "MiniMax-Remover")
                accept_nc = bool(body.get("accept_nc_license", False))
                from .models import REMOVAL_MODEL_KEYS, check_license_consent, check_models_downloaded

                if removal_method not in REMOVAL_MODEL_KEYS:
                    raise ValueError(f"unsupported removal_method: {removal_method!r}")
                check_license_consent(self.app.cfg, REMOVAL_MODEL_KEYS[removal_method], accept_inline=accept_nc)
                check_models_downloaded(self.app.cfg, REMOVAL_MODEL_KEYS[removal_method])
                inpaint_grow = int(body.get("inpaint_grow", 5))
                minimax_steps = int(body.get("minimax_steps", 6))
                minimax_resolution = int(body.get("minimax_resolution", 480))
                minimax_vae_tiling = bool(body.get("minimax_vae_tiling", False))
                propainterx_resolution = int(body.get("propainterx_resolution", 480))
                job = self.app.jobs.submit(
                    "removal",
                    sid,
                    lambda cb, cancel: self.app.adapter.run_removal(
                        sid,
                        removal_method=removal_method,
                        inpaint_grow=inpaint_grow,
                        minimax_steps=minimax_steps,
                        minimax_resolution=minimax_resolution,
                        minimax_vae_tiling=minimax_vae_tiling,
                        propainterx_resolution=propainterx_resolution,
                        accept_nc_license=accept_nc,
                        progress_cb=cb,
                        cancel_event=cancel,
                    ),
                )
                self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": job})
                return

            if path == "/api/session/removal/clear":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                updated = self.app.store.clear_subdir(sid, ("removal",), {"is_removed": False})
                self._send_json(HTTPStatus.OK, {"ok": True, "session": updated})
                return

            if path == "/api/session/export":
                sid = sanitize_session_id(str(body.get("session_id") or ""))
                output_dir = str(body.get("output_dir") or "").strip()
                if not output_dir:
                    output_dir = str(self.app.store.default_export_dir(sid))
                output_type = str(body.get("output_type") or "matting_matte")
                fmt = str(body.get("format") or "png_seq")
                object_id = int(body.get("object_id", -1))
                prefix = str(body.get("filename_prefix") or "")
                job = self.app.jobs.submit(
                    "export",
                    sid,
                    lambda cb, cancel: self.app.adapter.run_export(
                        sid,
                        output_dir=output_dir,
                        output_type=output_type,
                        fmt=fmt,
                        object_id=object_id,
                        filename_prefix=prefix,
                        progress_cb=cb,
                        cancel_event=cancel,
                    ),
                )
                self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": job})
                return

            if path == "/api/models/consent":
                raw_ids = body.get("license_ids")
                if not isinstance(raw_ids, list) or not raw_ids:
                    raise ValueError("license_ids must be a non-empty list")
                accepted = bool(body.get("accepted", False))
                updated_map = self.app.cfg.set_license_consent([str(x) for x in raw_ids], accepted)
                self._send_json(HTTPStatus.OK, {"ok": True, "accepted_nc_licenses": updated_map})
                return

            if path == "/api/models/download":
                raw_keys = body.get("keys")
                if not isinstance(raw_keys, list) or not raw_keys:
                    raise ValueError("keys must be a non-empty list")
                keys = [str(k) for k in raw_keys]
                accept_nc = bool(body.get("accept_nc_license", False))
                from .models import check_license_consent

                check_license_consent(self.app.cfg, keys, accept_inline=accept_nc)
                job = self.app.jobs.submit(
                    "download_models",
                    None,
                    lambda cb, cancel: {
                        "downloaded": download_models(
                            self.app.cfg,
                            keys,
                            accept_nc_license=accept_nc,
                            progress_cb=cb,
                            cancel_event=cancel,
                        )
                    },
                )
                self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": job})
                return

            if path == "/api/models/delete":
                key = str(body.get("key") or "")
                deleted = delete_model(self.app.cfg, key)
                self._send_json(HTTPStatus.OK, {"ok": True, "deleted": deleted})
                return

            if path == "/api/models/setup_sammie":
                backend = str(body.get("backend") or self.app.cfg.backend or "auto")
                job = self.app.jobs.submit(
                    "setup_sammie",
                    None,
                    lambda cb, cancel: setup_sammie_runtime(
                        self.app.cfg,
                        backend=backend,
                        run_sync=not self.app.cfg.mock,
                        progress_cb=cb,
                        cancel_event=cancel,
                    ),
                )
                self._send_json(HTTPStatus.ACCEPTED, {"ok": True, "job": job})
                return

            if path == "/api/job/cancel":
                job_id = str(body.get("id") or "").strip()
                if not job_id:
                    self._send_error_json(HTTPStatus.BAD_REQUEST, "missing job id")
                    return
                ok = self.app.jobs.cancel(job_id)
                if not ok:
                    self._send_error_json(HTTPStatus.NOT_FOUND, f"job not found: {job_id}")
                    return
                self._send_json(HTTPStatus.OK, {"ok": True, "cancelling": True})
                return

            self._send_error_json(HTTPStatus.NOT_FOUND, f"unknown route: {path}")
        except FileNotFoundError as exc:
            self._send_error_json(HTTPStatus.NOT_FOUND, str(exc), code="not_found")
        except ModelError as exc:
            self._send_error_json(exc.status, exc.message, code=exc.code, extra=exc.extra)
        except ValueError as exc:
            self._send_error_json(HTTPStatus.BAD_REQUEST, str(exc), code="bad_request")
        except json.JSONDecodeError as exc:
            self._send_error_json(HTTPStatus.BAD_REQUEST, f"invalid JSON: {exc}", code="bad_json")
        except Exception as exc:
            logger.exception("Unhandled POST error on %s: %s", path, exc)
            self._send_error_json(HTTPStatus.INTERNAL_SERVER_ERROR, str(exc), code="internal_error")


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="YZ Sammie roto 2 local HTTP daemon")
    parser.add_argument("--data-dir", default=None)
    parser.add_argument("--runtime-dir", default=None)
    parser.add_argument("--models-dir", default=None)
    parser.add_argument("--sessions-dir", default=None)
    parser.add_argument("--state-file", default=None)
    parser.add_argument("--mutex-name", default=None)
    parser.add_argument("--lock-file", default=None)
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--idle-timeout", type=int, default=DEFAULT_IDLE_TIMEOUT)
    parser.add_argument("--device", choices=("auto", "cuda", "mps", "cpu"), default="auto")
    parser.add_argument("--mock", action="store_true")
    parser.add_argument("--strict-models", action="store_true", help="Enforce 409 model_not_downloaded even in --mock mode.")
    return parser.parse_args(argv)


def _idle_watchdog(app: DaemonApp) -> None:
    timeout = app.cfg.idle_timeout
    if timeout <= 0:
        return
    while not app.stop_event.wait(1.0):
        busy, _ = app.jobs.active_any()
        if busy:
            app.touch()
            continue
        if app.idle_seconds() >= timeout:
            logger.info("Idle timeout (%ds) reached; shutting down.", timeout)
            app.request_shutdown()
            return


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    cfg = load_config(
        data_dir=args.data_dir,
        runtime_dir=args.runtime_dir,
        models_dir=args.models_dir,
        sessions_dir=args.sessions_dir,
        state_file=args.state_file,
        lock_file=args.lock_file,
        mutex_name=args.mutex_name,
        device_pref=args.device,
        mock=args.mock,
        strict_models=args.strict_models,
        idle_timeout=args.idle_timeout,
    )
    cfg.ensure_dirs()
    configure_logging(cfg.log_file)

    lock = SingleInstanceLock(cfg.mutex_name, cfg.lock_file)
    if not lock.acquire():
        logger.info("Another daemon instance already holds lock (%s); exiting 0.", cfg.mutex_name)
        return 0

    app: DaemonApp | None = None
    try:
        app = DaemonApp(cfg, port=args.port)
        app.write_daemon_json()
        logger.info(
            "Daemon listening on http://127.0.0.1:%d (pid=%d, mock=%s, backend=%s)",
            app.port,
            os.getpid(),
            cfg.mock,
            cfg.backend,
        )

        def _sig_handler(signum: int, frame: Any) -> None:
            logger.info("Received signal %s; shutting down.", signum)
            if app is not None:
                app.request_shutdown()

        for sig_name in ("SIGINT", "SIGTERM"):
            sig = getattr(signal, sig_name, None)
            if sig is not None:
                try:
                    signal.signal(sig, _sig_handler)
                except ValueError:
                    pass

        if cfg.idle_timeout > 0:
            threading.Thread(target=_idle_watchdog, args=(app,), name="sr2-idle", daemon=True).start()

        app.server.serve_forever(poll_interval=0.25)
        return 0
    finally:
        if app is not None:
            try:
                app.server.server_close()
            except Exception:
                pass
            app.remove_daemon_json_if_owned()
        lock.release()
