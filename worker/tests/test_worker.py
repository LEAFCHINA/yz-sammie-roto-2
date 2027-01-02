"""Comprehensive pytest suite for the YZ Sammie roto 2 local HTTP daemon."""

from __future__ import annotations

import hashlib
import http.server
import io
import json
import os
import socketserver
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path
from typing import Any

import numpy as np
import pytest
from PIL import Image

WORKER_DIR = Path(__file__).resolve().parent.parent
if str(WORKER_DIR) not in sys.path:
    sys.path.insert(0, str(WORKER_DIR))

from sr2_worker import bootstrap, config, models, sammie_adapter, session  # noqa: E402


# ---------------------------------------------------------------------------
# HTTP test client helpers
# ---------------------------------------------------------------------------


def _http_json(
    base_url: str,
    method: str,
    path: str,
    *,
    token: str | None = None,
    body: dict[str, Any] | None = None,
    timeout: float = 10.0,
) -> tuple[int, dict[str, Any]]:
    data = json.dumps(body).encode("utf-8") if body is not None else None
    headers = {"Content-Type": "application/json"} if body is not None else {}
    if token is not None:
        headers["X-YZSR-Token"] = token
    req = urllib.request.Request(base_url + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as err:
        raw = err.read().decode("utf-8", errors="replace")
        try:
            payload = json.loads(raw)
        except json.JSONDecodeError:
            payload = {"raw": raw}
        return err.code, payload


def _http_bytes(
    base_url: str,
    path: str,
    *,
    token: str | None = None,
    timeout: float = 10.0,
) -> tuple[int, bytes, str]:
    headers = {"X-YZSR-Token": token} if token is not None else {}
    req = urllib.request.Request(base_url + path, headers=headers, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, resp.read(), resp.headers.get("Content-Type", "")
    except urllib.error.HTTPError as err:
        return err.code, err.read(), err.headers.get("Content-Type", "")


def _wait_for_job(base_url: str, token: str, job_id: str, timeout: float = 15.0) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        code, data = _http_json(base_url, "GET", f"/api/job?id={urllib.parse.quote(job_id)}", token=token)
        assert code == 200, data
        job = data["job"]
        if job["status"] in ("completed", "failed", "cancelled"):
            return job
        time.sleep(0.05)
    raise AssertionError(f"job {job_id} timed out")


def _spawn_daemon(
    data_dir: Path,
    *,
    mutex_suffix: str,
    extra_args: list[str] | None = None,
) -> tuple[subprocess.Popen[str], str, str, Path]:
    state_file = data_dir / "daemon.json"
    cmd = [
        sys.executable,
        str(WORKER_DIR / "start_worker.py"),
        "--data-dir",
        str(data_dir),
        "--state-file",
        str(state_file),
        "--mutex-name",
        f"Local\\BAE_SR2_Test_{mutex_suffix}_{os.getpid()}",
        "--lock-file",
        str(data_dir / "daemon.lock"),
        "--port",
        "0",
        "--mock",
        *(extra_args or []),
    ]
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    deadline = time.monotonic() + 10.0
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            out, err = proc.communicate()
            raise AssertionError(f"daemon exited early ({proc.returncode}): {out} {err}")
        if state_file.is_file():
            info = json.loads(state_file.read_text(encoding="utf-8"))
            base_url = f"http://127.0.0.1:{info['port']}"
            try:
                code, health = _http_json(base_url, "GET", "/health", timeout=1.0)
                if code == 200 and health.get("ok"):
                    return proc, base_url, info["token"], state_file
            except OSError:
                pass
        time.sleep(0.05)
    proc.kill()
    try:
        out, err = proc.communicate(timeout=3.0)
    except subprocess.TimeoutExpired:
        out, err = "", ""
    log_path = data_dir / "daemon.log"
    log_tail = ""
    if log_path.is_file():
        try:
            log_tail = "\n".join(log_path.read_text(encoding="utf-8", errors="replace").splitlines()[-40:])
        except OSError:
            pass
    raise AssertionError(
        f"daemon did not become ready in time\nstdout: {out}\nstderr: {err}\ndaemon.log:\n{log_tail}"
    )


def _stop_daemon(proc: subprocess.Popen[str], base_url: str, token: str) -> None:
    try:
        _http_json(base_url, "POST", "/shutdown", token=token, body={}, timeout=3.0)
    except OSError:
        pass
    try:
        proc.wait(timeout=5.0)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=3.0)


@pytest.fixture()
def mock_daemon(tmp_path: Path):
    data_dir = tmp_path / "data_mock_中文"
    proc, base_url, token, state_file = _spawn_daemon(data_dir, mutex_suffix="main")
    try:
        yield {
            "proc": proc,
            "base_url": base_url,
            "token": token,
            "data_dir": data_dir,
            "state_file": state_file,
        }
    finally:
        _stop_daemon(proc, base_url, token)


# ---------------------------------------------------------------------------
# Catalog, config & bootstrap unit tests
# ---------------------------------------------------------------------------


def test_model_catalog_matches_protocol() -> None:
    assert len(models.MODEL_REGISTRY) == 13
    keys = {m.key for m in models.MODEL_REGISTRY}
    assert keys == {
        "Base",
        "Large",
        "Efficient",
        "Anime",
        "matanyone",
        "matanyone2",
        "videomama",
        "svd_vae",
        "minimax_transformer",
        "minimax_vae",
        "propainter",
        "flow_completion",
        "memfof",
    }
    for m in models.MODEL_REGISTRY:
        assert len(m.md5) == 32
        assert m.size_bytes > 0
        assert m.url.startswith("https://")
    assert not models.MODEL_BY_KEY["Base"].non_commercial
    assert not models.MODEL_BY_KEY["Anime"].non_commercial
    assert not models.MODEL_BY_KEY["memfof"].non_commercial
    assert models.MODEL_BY_KEY["matanyone2"].non_commercial
    assert models.MODEL_BY_KEY["videomama"].license_id == "cc-by-nc-4.0"
    assert models.MODEL_BY_KEY["svd_vae"].license_id == "stability-community"


def test_config_env_override_and_backend_hash(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("SAMMIEROTO2_DATA_DIR", str(tmp_path / "alias_dir"))
    monkeypatch.delenv("YZ_SR2_DATA_DIR", raising=False)
    assert config.resolve_base_dir() == (tmp_path / "alias_dir").resolve()

    monkeypatch.setenv("YZ_SR2_DATA_DIR", str(tmp_path / "primary_dir"))
    assert config.resolve_base_dir() == (tmp_path / "primary_dir").resolve()

    h1 = config.compute_backend_hash()
    h2 = config.compute_backend_hash()
    assert len(h1) == 64
    assert h1 == h2


def test_default_base_dir_unified_and_legacy_reuse(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("YZ_SR2_DATA_DIR", raising=False)
    monkeypatch.delenv("SAMMIEROTO2_DATA_DIR", raising=False)
    bae_base = tmp_path / "BAE"
    legacy = bae_base / "SammieRoto2"
    preferred = bae_base / "YZSammieRoto2"

    # Fresh install -> YZSammieRoto2
    assert config.resolve_app_data_dir_under(bae_base) == preferred.resolve()

    # Empty legacy folder (unpopulated) -> still prefers YZSammieRoto2
    legacy.mkdir(parents=True)
    assert config.resolve_app_data_dir_under(bae_base) == preferred.resolve()

    # Populated legacy folder -> reused cleanly (preserves existing models & venv)
    (legacy / "models").mkdir()
    assert config.resolve_app_data_dir_under(bae_base) == legacy.resolve()

    # Both populated -> YZSammieRoto2 wins over legacy
    (preferred / "config.json").parent.mkdir(parents=True, exist_ok=True)
    (preferred / "config.json").write_text("{}", encoding="utf-8")
    assert config.resolve_app_data_dir_under(bae_base) == preferred.resolve()

    # default_base_dir() honors LOCALAPPDATA on Windows when env overrides are unset
    if sys.platform == "win32":
        monkeypatch.setenv("LOCALAPPDATA", str(tmp_path))
        assert config.default_base_dir() == preferred.resolve()


def test_bootstrap_safe_zip_seed_and_link(tmp_path: Path) -> None:
    zip_path = tmp_path / "sammie.zip"
    with zipfile.ZipFile(zip_path, "w") as zf:
        zf.writestr("Sammie-Roto-2/sammie/sammie.py", "# stub\n")
        zf.writestr("Sammie-Roto-2/checkpoints/1x_binary_mask_smooth.pth", b"seed-bytes")
        zf.writestr("Sammie-Roto-2/checkpoints/minimax/scheduler/scheduler_config.json", "{}")
        zf.writestr("Sammie-Roto-2/.venv/should_skip.txt", "skip")

    runtime_dir = tmp_path / "runtime" / "Sammie-Roto-2"
    models_dir = tmp_path / "models"
    (models_dir / "minimax" / "scheduler").mkdir(parents=True)
    existing_cfg = models_dir / "minimax" / "scheduler" / "scheduler_config.json"
    existing_cfg.write_text('{"keep":true}', encoding="utf-8")

    count = bootstrap.safe_extract_zip(zip_path, runtime_dir)
    assert count == 3
    assert (runtime_dir / "sammie" / "sammie.py").is_file()
    assert not (runtime_dir / ".venv" / "should_skip.txt").exists()

    seeded = bootstrap.seed_checkpoints_dist(runtime_dir, models_dir)
    assert seeded == 1
    assert (models_dir / "1x_binary_mask_smooth.pth").read_bytes() == b"seed-bytes"
    assert json.loads(existing_cfg.read_text(encoding="utf-8")) == {"keep": True}

    link = bootstrap.ensure_checkpoints_link(runtime_dir, models_dir)
    assert (link / "1x_binary_mask_smooth.pth").read_bytes() == b"seed-bytes"
    # Idempotent re-call
    assert bootstrap.ensure_checkpoints_link(runtime_dir, models_dir) == link
    # Unlinking must preserve models_dir contents
    bootstrap._remove_link(link)
    assert (models_dir / "1x_binary_mask_smooth.pth").is_file()

    # Zip-slip rejection
    bad_zip = tmp_path / "bad.zip"
    with zipfile.ZipFile(bad_zip, "w") as zf:
        zf.writestr("Sammie-Roto-2/../../escape.txt", "nope")
    with pytest.raises(ValueError, match="unsafe zip entry"):
        bootstrap.safe_extract_zip(bad_zip, runtime_dir)


def test_streaming_downloader_md5_and_cancel(tmp_path: Path) -> None:
    payload = b"hello-sammie-weights-" * 4096
    good_md5 = hashlib.md5(payload).hexdigest()

    class _Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, fmt: str, *args: Any) -> None:
            return None

        def do_GET(self) -> None:  # noqa: N802
            self.send_response(200)
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

    class _FastThreadingHTTPServer(http.server.ThreadingHTTPServer):
        def server_bind(self) -> None:
            # Skip HTTPServer.server_bind()'s socket.getfqdn() call (stalls on macOS reverse DNS).
            socketserver.TCPServer.server_bind(self)
            host, port = self.server_address[:2]
            self.server_name = str(host)
            self.server_port = int(port)

    srv = _FastThreadingHTTPServer(("127.0.0.1", 0), _Handler)
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    try:
        url = f"http://127.0.0.1:{port}/weights.bin"
        dest = tmp_path / "weights.bin"
        events: list[dict[str, Any]] = []
        models.download_stream_to_file(
            url=url,
            dest_path=dest,
            expected_size=len(payload),
            expected_md5=good_md5,
            progress_cb=events.append,
            chunk_size=8192,
        )
        assert dest.read_bytes() == payload
        assert not dest.with_name(dest.name + ".part").exists()
        assert any(e.get("stage") == "verifying" for e in events)

        bad_dest = tmp_path / "bad.bin"
        with pytest.raises(ValueError, match="MD5 mismatch"):
            models.download_stream_to_file(
                url=url,
                dest_path=bad_dest,
                expected_size=len(payload),
                expected_md5="0" * 32,
            )
        assert not bad_dest.exists()
        assert not bad_dest.with_name(bad_dest.name + ".part").exists()

        cancel_ev = threading.Event()
        cancel_ev.set()
        cancel_dest = tmp_path / "cancelled.bin"
        with pytest.raises(models.DownloadCancelledError):
            models.download_stream_to_file(url=url, dest_path=cancel_dest, cancel_event=cancel_ev)
        assert not cancel_dest.exists()
        assert not cancel_dest.with_name(cancel_dest.name + ".part").exists()
    finally:
        srv.shutdown()
        srv.server_close()


def test_real_adapter_videomama_pipeline_fix_and_no_cv_removal(tmp_path: Path) -> None:
    cfg = config.load_config(data_dir=tmp_path / "rt", mock=False)
    store = session.SessionStore(cfg.sessions_dir)
    adapter = sammie_adapter.SammieAdapter(cfg, store)

    class _FakeVideoMaMa:
        def __init__(self) -> None:
            # Mimics upstream v2.5.1 bug: self.pipeline intentionally omitted!
            pass

    class _FakeMattingMod:
        VideoMaMaManager = _FakeVideoMaMa
        MatAnyManager = object

    adapter._sammie_matting = _FakeMattingMod
    mgr = adapter._create_matting_manager_safe("VideoMaMa")
    assert hasattr(mgr, "pipeline") and mgr.pipeline is None

    # Verify adapter source never calls removed run_object_removal_cv
    src_text = Path(sammie_adapter.__file__).read_text(encoding="utf-8")
    assert "run_object_removal_cv" not in src_text
    assert "run_object_removal_propainterx" in src_text


def test_headless_pyside6_stubs_and_matany_combined_fallback(tmp_path: Path) -> None:
    sammie_adapter._install_headless_qt_modules()
    from PySide6.QtCore import QObject, QThread, Qt, Signal, Slot  # type: ignore
    from PySide6.QtGui import QColor, QImage, QPainter, QPixmap, QPointF  # type: ignore
    from PySide6.QtWidgets import (  # type: ignore
        QApplication,
        QDialog,
        QDialogButtonBox,
        QHBoxLayout,
        QLabel,
        QMessageBox,
        QProgressBar,
        QProgressDialog,
        QPushButton,
        QSlider,
        QTableWidget,
        QVBoxLayout,
        QWidget,
    )

    assert QProgressDialog is sammie_adapter.HeadlessProgressDialog
    assert QApplication is sammie_adapter.HeadlessQApplication
    assert QMessageBox is sammie_adapter.HeadlessQMessageBox

    @Slot(int)
    def _decorated(v: int) -> int:
        return v + 1

    assert _decorated(2) == 3

    class _CustomDialog(QDialog):
        pass

    class _CustomWidget(QWidget):
        pass

    assert _CustomDialog() is not None and _CustomWidget() is not None
    assert QDialogButtonBox is not None and QLabel is not None and QProgressBar is not None
    assert QVBoxLayout is not None and QHBoxLayout is not None and QTableWidget is not None
    assert QPushButton is not None and QSlider is not None and QObject is not None and QThread is not None
    assert QPixmap is not None and QImage is not None and QPainter is not None and QColor is not None and QPointF is not None
    assert Signal() is not None and Qt.AlignmentFlag.AlignCenter is not None

    # Verify matting fallback to 0.png only happens when matany_combined is True.
    store = session.SessionStore(tmp_path / "sessions")
    sid = "sr2-comb0001"
    sdir = store.attach(sid) and store.session_dir(sid)
    session.write_image_png(sdir / "matting" / "00000" / "0.png", np.full((8, 8), 200, dtype=np.uint8))
    state = store.read_state(sid)
    state["status"]["has_matting"] = True
    state["status"]["matany_combined"] = False
    store.save_state(sid, state, bump_revision=True)
    assert store._select_mask_map(sdir, store.read_state(sid), True, 0, 1) == {}

    state = store.read_state(sid)
    state["status"]["matany_combined"] = True
    store.save_state(sid, state, bump_revision=True)
    assert 0 in store._select_mask_map(sdir, store.read_state(sid), True, 0, 1)


def test_real_load_unpacks_detect_image_sequence_tuple(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    seq_dir = tmp_path / "seq"
    seq_dir.mkdir()
    frame_paths: list[str] = []
    for i in range(3):
        p = seq_dir / f"shot_{i + 10:04d}.png"
        session.write_image_png(p, np.full((16, 24, 3), i * 50, dtype=np.uint8))
        frame_paths.append(str(p))

    cfg = config.load_config(data_dir=tmp_path / "rt", mock=False)
    store = session.SessionStore(cfg.sessions_dir)
    adapter = sammie_adapter.SammieAdapter(cfg, store)

    class _FakeSammieMod:
        @staticmethod
        def detect_image_sequence(path: str) -> tuple[bool, list[str], str]:
            return True, frame_paths, "shot_"

        @staticmethod
        def get_sequence_start_frame(files: list[str]) -> int:
            assert all(isinstance(f, str) for f in files)
            return 10

        @staticmethod
        def read_image(path: str) -> np.ndarray | None:
            return session.read_image_bgr(Path(path))

    adapter._sammie_mod = _FakeSammieMod
    monkeypatch.setattr(adapter, "_bind_real_session", lambda sid: store.ensure_dirs(sid))
    st = adapter.load_source("sr2-seq0001", str(seq_dir))
    assert st["source"]["total_frames"] == 3
    assert st["source"]["source_start_frame"] == 10
    assert st["status"]["loaded"] is True


def test_non_exr_load_skips_torch_engine_and_emits_preview_ready(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    seq_dir = tmp_path / "fast_seq"
    seq_dir.mkdir()
    for i in range(6):
        p = seq_dir / f"clip_{i + 1:04d}.png"
        session.write_image_png(p, np.full((32, 48, 3), i * 35, dtype=np.uint8), compression=1)

    cfg = config.load_config(data_dir=tmp_path / "rt", mock=False)
    store = session.SessionStore(cfg.sessions_dir)
    adapter = sammie_adapter.SammieAdapter(cfg, store)

    def _forbid_engine(*args: Any, **kwargs: Any) -> None:
        raise AssertionError("_ensure_real_engine must NOT run for non-EXR sequence load!")

    monkeypatch.setattr(adapter, "_ensure_real_engine", _forbid_engine)
    monkeypatch.setattr(adapter, "_bind_real_session", _forbid_engine)

    events: list[dict[str, Any]] = []
    st = adapter.load_source("sr2-fast0001", str(seq_dir), progress_cb=events.append)
    assert st["source"]["total_frames"] == 6
    assert st["source"]["source_start_frame"] == 1
    assert st["status"]["loaded"] is True
    first_decode = next(e for e in events if e.get("stage") == "decoding_frames")
    assert first_decode["current_frame"] == 0
    assert first_decode["total_frames"] == 6
    assert first_decode["preview_ready"] is True
    assert first_decode["progress"] > 0.0
    assert (store.frames_dir("sr2-fast0001") / "00000.png").is_file()
    assert not (store.session_dir("sr2-fast0001") / "frames").exists()


def test_duplicate_load_returns_existing_job_and_compression_roundtrip(tmp_path: Path) -> None:
    import cv2  # type: ignore

    p = tmp_path / "comp.png"
    img = np.arange(64 * 64 * 3, dtype=np.uint8).reshape((64, 64, 3))
    session.write_image_png(p, img, compression=1)
    loaded = session.read_image_bgr(p)
    assert loaded is not None and np.array_equal(loaded, img)

    # Generate a tiny real 16-frame mp4 video to test deduped /api/session/load & real decode progress.
    vid_path = tmp_path / "tiny.mp4"
    writer = cv2.VideoWriter(str(vid_path), cv2.VideoWriter_fourcc(*"mp4v"), 24.0, (160, 90))
    for i in range(16):
        writer.write(np.full((90, 160, 3), (i * 12, 80, 200 - i * 8), dtype=np.uint8))
    writer.release()

    data_dir = tmp_path / "dedup_data"
    cfg = config.load_config(data_dir=data_dir, mock=False)
    app = None
    from sr2_worker import server as sr2_server

    app = sr2_server.DaemonApp(cfg, port=0)
    t = threading.Thread(target=app.server.serve_forever, daemon=True)
    t.start()
    try:
        base_url = f"http://127.0.0.1:{app.port}"
        token = app.token
        sid = "sr2-dedup0001"
        assert _http_json(base_url, "POST", "/api/session/attach", token=token, body={"session_id": sid})[0] == 200

        c1, r1 = _http_json(base_url, "POST", "/api/session/load", token=token, body={"session_id": sid, "source_path": str(vid_path)})
        c2, r2 = _http_json(base_url, "POST", "/api/session/load", token=token, body={"session_id": sid, "source_path": str(vid_path)})
        assert c1 == 202 and c2 == 202
        # If first job is still running when second arrives, IDs must match; never spawn two concurrent decodes.
        if r1["job"]["status"] == "running":
            assert r2["job"]["id"] == r1["job"]["id"] or r1["job"]["status"] == "completed"
        finished = _wait_for_job(base_url, token, r1["job"]["id"])
        assert finished["status"] == "completed", finished
        assert finished["total_frames"] == 16
        assert finished["preview_ready"] is True
        assert (app.store.frames_dir(sid) / "00000.png").is_file()
        assert (app.store.frames_dir(sid) / "00015.png").is_file()
        assert not (app.store.session_dir(sid) / "frames").exists()

        # Frame 0 preview must be servable directly over HTTP.
        fc, fbody, fct = _http_bytes(base_url, f"/api/session/frame?session_id={sid}&frame=0&view=source&token={token}")
        assert fc == 200 and fct == "image/png" and len(fbody) > 100
    finally:
        app.request_shutdown()
        app.server.server_close()


def test_unicode_image_roundtrip(tmp_path: Path) -> None:
    uni_dir = tmp_path / "素材目录_测试"
    p = uni_dir / "帧_00001.png"
    arr = np.full((32, 48, 3), (12, 90, 220), dtype=np.uint8)
    session.write_image_png(p, arr)
    loaded = session.read_image_bgr(p)
    assert loaded is not None
    assert loaded.shape == arr.shape
    assert np.array_equal(loaded, arr)


# ---------------------------------------------------------------------------
# Live daemon HTTP integration tests
# ---------------------------------------------------------------------------


def test_single_instance_auth_health_and_static(mock_daemon: dict[str, Any]) -> None:
    base_url = mock_daemon["base_url"]
    token = mock_daemon["token"]
    data_dir = mock_daemon["data_dir"]
    state_file = mock_daemon["state_file"]
    assert len(token) == 32

    # Unauthenticated /health omits local paths
    code, health_pub = _http_json(base_url, "GET", "/health")
    assert code == 200
    assert health_pub["ok"] is True
    assert health_pub["service"] == "yz-sammie-roto-2"
    assert health_pub["version"] == "0.1.1"
    assert health_pub["sammie_version"] == "2.5.1"
    assert health_pub["runtime_ready"] is True
    assert "models_dir" not in health_pub

    # Authenticated /health includes local paths and backend hash
    code, health_auth = _http_json(base_url, "GET", "/health", token=token)
    assert code == 200
    assert "models_dir" in health_auth
    assert len(health_auth["backend_hash"]) == 64

    # Auth enforcement
    assert _http_json(base_url, "GET", "/api/sessions")[0] == 401
    assert _http_json(base_url, "GET", "/api/models", token="deadbeef")[0] == 401
    assert _http_json(base_url, "POST", "/shutdown", token="wrong", body={})[0] == 401

    # Single-instance second launch exits 0 without clobbering daemon.json
    orig_json = state_file.read_text(encoding="utf-8")
    proc2 = subprocess.run(
        [
            sys.executable,
            str(WORKER_DIR / "start_worker.py"),
            "--data-dir",
            str(data_dir),
            "--state-file",
            str(state_file),
            "--mutex-name",
            json.loads(orig_json)["mutex_name"] if "mutex_name" in json.loads(orig_json) else f"Local\\BAE_SR2_Test_main_{os.getpid()}",
            "--lock-file",
            str(data_dir / "daemon.lock"),
            "--mock",
        ],
        capture_output=True,
        text=True,
        timeout=10,
        check=False,
    )
    assert proc2.returncode == 0
    assert state_file.read_text(encoding="utf-8") == orig_json

    # Static UI serving + path traversal blocked on /static/
    for ui_route, expected_ct in (
        ("/studio", "text/html"),
        ("/studio/", "text/html"),
        ("/static/app.js", "javascript"),
        ("/static/styles.css", "text/css"),
        ("/static/i18n.js", "javascript"),
    ):
        s_code, s_body, s_ct = _http_bytes(base_url, ui_route)
        assert s_code == 200 and len(s_body) > 100, (ui_route, s_code)
        assert expected_ct in s_ct, (ui_route, s_ct)
    assert _http_bytes(base_url, "/static/..%2f..%2fconfig.py")[0] == 404
    assert _http_json(base_url, "POST", "/api/heartbeat", token=token, body={})[0] == 200


def test_full_mock_pipeline_and_multisession_isolation(mock_daemon: dict[str, Any], tmp_path: Path) -> None:
    base_url = mock_daemon["base_url"]
    token = mock_daemon["token"]
    s1 = "sr2-alpha0001"
    s2 = "sr2-beta00002"

    # Attach two isolated sessions
    code, a1 = _http_json(base_url, "POST", "/api/session/attach", token=token, body={"session_id": s1, "host_context": {"source_width": 320, "source_height": 180, "source_fps": 24.0}})
    assert code == 200 and a1["session"]["session_id"] == s1
    code, a2 = _http_json(base_url, "POST", "/api/session/attach", token=token, body={"session_id": s2})
    assert code == 200 and a2["session"]["session_id"] == s2

    # Load mock clip in s1
    code, load_resp = _http_json(base_url, "POST", "/api/session/load", token=token, body={"session_id": s1, "source_path": "mock://素材_shot01.mp4"})
    assert code == 202
    job = _wait_for_job(base_url, token, load_resp["job"]["id"])
    assert job["status"] == "completed", job

    code, st1 = _http_json(base_url, "GET", f"/api/session/state?session_id={s1}", token=token)
    assert code == 200
    assert st1["session"]["status"]["loaded"] is True
    assert st1["session"]["source"]["total_frames"] == 12
    rev = st1["session"]["revision"]
    assert rev >= 1

    # s2 stays completely isolated
    code, st2 = _http_json(base_url, "GET", f"/api/session/state?session_id={s2}", token=token)
    assert st2["session"]["status"]["loaded"] is False
    assert st2["session"]["revision"] == 0

    # Points add (+ and -), remove, undo, rename, clear
    code, p1 = _http_json(base_url, "POST", "/api/session/points/add", token=token, body={"session_id": s1, "frame": 0, "object_id": 0, "positive": True, "x": 100, "y": 90})
    assert code == 200 and p1["revision"] > rev
    rev = p1["revision"]
    code, p2 = _http_json(base_url, "POST", "/api/session/points/add", token=token, body={"session_id": s1, "frame": 0, "object_id": 0, "positive": False, "x": 105, "y": 92})
    assert code == 200 and len(p2["points"]) == 2 and p2["revision"] > rev
    rev = p2["revision"]
    code, p3 = _http_json(base_url, "POST", "/api/session/points/add", token=token, body={"session_id": s1, "frame": 1, "object_id": 1, "positive": True, "x": 160, "y": 90})
    assert code == 200 and len(p3["points"]) == 3
    code, ren = _http_json(base_url, "POST", "/api/session/objects/rename", token=token, body={"session_id": s1, "object_id": 0, "name": "Hero"})
    assert code == 200 and any(o["name"] == "Hero" for o in ren["objects"])
    code, rem = _http_json(base_url, "POST", "/api/session/points/remove", token=token, body={"session_id": s1, "frame": 0, "object_id": 0, "x": 106, "y": 92})
    assert code == 200 and len(rem["points"]) == 2
    code, und = _http_json(base_url, "POST", "/api/session/points/undo", token=token, body={"session_id": s1})
    assert code == 200 and und["removed"]["object_id"] == 1 and len(und["points"]) == 1
    code, clr = _http_json(base_url, "POST", "/api/session/points/clear", token=token, body={"session_id": s1, "scope": "frame", "frame": 99})
    assert code == 200 and len(clr["points"]) == 1
    rev = clr["revision"]

    # Propagate / track
    code, trk = _http_json(base_url, "POST", "/api/session/track", token=token, body={"session_id": s1, "direction": "full", "sam_model": "Anime"})
    assert code == 202
    assert _wait_for_job(base_url, token, trk["job"]["id"])["status"] == "completed"

    # Dedupe & undo
    code, ded = _http_json(base_url, "POST", "/api/session/dedupe", token=token, body={"session_id": s1, "sensitivity": 1.2})
    assert code == 202
    assert _wait_for_job(base_url, token, ded["job"]["id"])["status"] == "completed"
    code, dundo = _http_json(base_url, "POST", "/api/session/dedupe/undo", token=token, body={"session_id": s1})
    assert code == 200 and dundo["session"]["status"]["is_deduplicated"] is False

    # NC license consent gate (403) before matting & removal
    code, mat_deny = _http_json(base_url, "POST", "/api/session/matting", token=token, body={"session_id": s1, "matting_model": "MatAnyone2"})
    assert code == 403 and mat_deny["code"] == "license_consent_required"
    assert "s-lab-1.0" in mat_deny["required_licenses"]

    code, vm_deny = _http_json(base_url, "POST", "/api/session/matting", token=token, body={"session_id": s1, "matting_model": "VideoMaMa"})
    assert code == 403 and set(vm_deny["required_licenses"]) == {"cc-by-nc-4.0", "stability-community"}

    code, rem_deny = _http_json(base_url, "POST", "/api/session/removal", token=token, body={"session_id": s1, "removal_method": "MiniMax-Remover"})
    assert code == 403 and rem_deny["required_licenses"] == ["cc-by-nc-4.0"]

    code, dl_deny = _http_json(base_url, "POST", "/api/models/download", token=token, body={"keys": ["matanyone2"]})
    assert code == 403 and dl_deny["code"] == "license_consent_required"

    # Accept NC licenses and persist into config.json
    code, consent = _http_json(
        base_url,
        "POST",
        "/api/models/consent",
        token=token,
        body={"license_ids": ["s-lab-1.0", "cc-by-nc-4.0", "stability-community"], "accepted": True},
    )
    assert code == 200 and consent["accepted_nc_licenses"]["s-lab-1.0"] is True
    saved_cfg = json.loads((mock_daemon["data_dir"] / "config.json").read_text(encoding="utf-8"))
    assert saved_cfg["accepted_nc_licenses"]["cc-by-nc-4.0"] is True

    # Matting & Removal (both MiniMax-Remover and ProPainterX)
    code, mat_ok = _http_json(base_url, "POST", "/api/session/matting", token=token, body={"session_id": s1, "matting_model": "MatAnyone2"})
    assert code == 202
    assert _wait_for_job(base_url, token, mat_ok["job"]["id"])["status"] == "completed"

    code, rem_ok = _http_json(base_url, "POST", "/api/session/removal", token=token, body={"session_id": s1, "removal_method": "ProPainterX"})
    assert code == 202
    assert _wait_for_job(base_url, token, rem_ok["job"]["id"])["status"] == "completed"

    # Cleanup bake & neutral reset
    code, s_upd = _http_json(base_url, "POST", "/api/session/settings", token=token, body={"session_id": s1, "grow": 2, "matany_gamma": 1.3})
    assert code == 200
    code, cln = _http_json(base_url, "POST", "/api/session/cleanup/apply", token=token, body={"session_id": s1})
    assert code == 202
    assert _wait_for_job(base_url, token, cln["job"]["id"])["status"] == "completed"
    code, st_after = _http_json(base_url, "GET", f"/api/session/state?session_id={s1}", token=token)
    assert st_after["session"]["status"]["has_masks_clean"] is True
    assert st_after["session"]["status"]["has_matting_clean"] is True
    assert st_after["session"]["revision"] > rev

    # Frame previews across all 9 views + max_dim
    for view in ("source", "seg_edit", "seg_matte", "seg_cutout", "seg_bgcolor", "matting_matte", "matting_cutout", "matting_bgcolor", "removal"):
        code, body, ctype = _http_bytes(
            base_url,
            f"/api/session/frame?session_id={s1}&frame=0&view={view}&object_id=-1&show_masks=1&show_outlines=1&max_dim=160&token={token}",
        )
        assert code == 200, (view, body)
        assert ctype == "image/png"
        im = Image.open(io.BytesIO(body))
        assert max(im.size) <= 160

    # Export PNG sequence
    exp_dir = tmp_path / "exports"
    code, exp = _http_json(
        base_url,
        "POST",
        "/api/session/export",
        token=token,
        body={"session_id": s1, "output_dir": str(exp_dir), "output_type": "matting_alpha", "format": "png_seq", "filename_prefix": "shot01"},
    )
    assert code == 202
    exp_job = _wait_for_job(base_url, token, exp["job"]["id"])
    assert exp_job["status"] == "completed" and exp_job["result"]["files"] == 12
    assert (exp_dir / "shot01_00000.png").is_file()

    # Clear endpoints & sessions list
    assert _http_json(base_url, "POST", "/api/session/removal/clear", token=token, body={"session_id": s1})[0] == 200
    assert _http_json(base_url, "POST", "/api/session/matting/clear", token=token, body={"session_id": s1})[0] == 200
    assert _http_json(base_url, "POST", "/api/session/tracking/clear", token=token, body={"session_id": s1, "keep_points": False})[0] == 200
    code, listed = _http_json(base_url, "GET", "/api/sessions", token=token)
    assert code == 200 and {s["session_id"] for s in listed["sessions"]} >= {s1, s2}


def test_strict_models_409_and_cancel_and_idle_exit(tmp_path: Path) -> None:
    data_dir = tmp_path / "strict_data"
    proc, base_url, token, state_file = _spawn_daemon(
        data_dir,
        mutex_suffix="strict",
        extra_args=["--strict-models", "--idle-timeout", "3"],
    )
    try:
        sid = "sr2-strict001"
        assert _http_json(base_url, "POST", "/api/session/attach", token=token, body={"session_id": sid})[0] == 200
        assert _http_json(base_url, "POST", "/api/models/consent", token=token, body={"license_ids": ["s-lab-1.0", "cc-by-nc-4.0"], "accepted": True})[0] == 200

        code, e1 = _http_json(base_url, "POST", "/api/session/points/add", token=token, body={"session_id": sid, "frame": 0, "object_id": 0, "positive": True, "x": 10, "y": 10})
        assert code == 409 and e1["code"] == "model_not_downloaded" and "Base" in e1["missing_models"]

        code, e2 = _http_json(base_url, "POST", "/api/session/track", token=token, body={"session_id": sid, "sam_model": "Anime"})
        assert code == 409 and e2["code"] == "model_not_downloaded" and "Anime" in e2["missing_models"]

        code, e3 = _http_json(base_url, "POST", "/api/session/matting", token=token, body={"session_id": sid, "matting_model": "MatAnyone2"})
        assert code == 409 and e3["code"] == "model_not_downloaded" and "matanyone2" in e3["missing_models"]

        code, e4 = _http_json(base_url, "POST", "/api/session/removal", token=token, body={"session_id": sid, "removal_method": "MiniMax-Remover"})
        assert code == 409 and e4["code"] == "model_not_downloaded" and set(e4["missing_models"]) == {"minimax_transformer", "minimax_vae"}

        # Cancel a job immediately
        code, load_j = _http_json(base_url, "POST", "/api/session/load", token=token, body={"session_id": sid, "source_path": "mock://x.mp4", "start_frame": 0, "end_frame": 59})
        assert code == 202
        c_code, c_res = _http_json(base_url, "POST", "/api/job/cancel", token=token, body={"id": load_j["job"]["id"]})
        assert c_code == 200 and c_res["cancelling"] is True
        finished = _wait_for_job(base_url, token, load_j["job"]["id"])
        assert finished["status"] in ("cancelled", "completed")

        # Verify idle auto-exit kicks in and removes daemon.json
        rc = proc.wait(timeout=8.0)
        assert rc == 0
        assert not state_file.exists()
    finally:
        if proc.poll() is None:
            _stop_daemon(proc, base_url, token)


def test_project_side_storage_light_heavy_split_migration_and_apply_return(mock_daemon: dict[str, Any], tmp_path: Path) -> None:
    base_url = mock_daemon["base_url"]
    token = mock_daemon["token"]
    data_dir: Path = mock_daemon["data_dir"]

    # 1. Saved project storage: lightweight results inside project dir, heavy frames strictly in frames_cache.
    proj_dir = tmp_path / "proj_便携测试"
    proj_path = proj_dir / "demo.bae"
    sid = "sr2-proj0001"
    proj_storage = proj_dir / "YZ_SammieRoto2" / sid
    proj_export = proj_dir / "YZ_SammieRoto2_Exports"

    code, att = _http_json(
        base_url,
        "POST",
        "/api/session/attach",
        token=token,
        body={
            "session_id": sid,
            "project_path": str(proj_path),
            "project_dir": str(proj_dir),
            "storage_dir": str(proj_storage),
            "storage_mode": "project",
            "default_export_dir": str(proj_export),
        },
    )
    assert code == 200
    assert att["session"]["storage_mode"] == "project"
    assert Path(att["session"]["storage_dir"]) == proj_storage.resolve()
    assert Path(att["session"]["default_export_dir"]) == proj_export.resolve()
    assert Path(att["session"]["frames_cache_dir"]) == (data_dir / "frames_cache" / sid / "frames").resolve()

    code, consent = _http_json(
        base_url,
        "POST",
        "/api/models/consent",
        token=token,
        body={"license_ids": ["s-lab-1.0", "cc-by-nc-4.0"], "accepted": True},
    )
    assert code == 200

    code, lj = _http_json(base_url, "POST", "/api/session/load", token=token, body={"session_id": sid, "source_path": "mock://proj.mp4"})
    assert code == 202 and _wait_for_job(base_url, token, lj["job"]["id"])["status"] == "completed"
    code, pt = _http_json(base_url, "POST", "/api/session/points/add", token=token, body={"session_id": sid, "frame": 0, "object_id": 0, "positive": True, "x": 120, "y": 90})
    assert code == 200
    code, tr = _http_json(base_url, "POST", "/api/session/track", token=token, body={"session_id": sid, "direction": "full"})
    assert code == 202 and _wait_for_job(base_url, token, tr["job"]["id"])["status"] == "completed"
    code, mt = _http_json(base_url, "POST", "/api/session/matting", token=token, body={"session_id": sid, "matting_model": "MatAnyone2"})
    assert code == 202 and _wait_for_job(base_url, token, mt["job"]["id"])["status"] == "completed"
    code, rm = _http_json(base_url, "POST", "/api/session/removal", token=token, body={"session_id": sid, "removal_method": "MiniMax-Remover"})
    assert code == 202 and _wait_for_job(base_url, token, rm["job"]["id"])["status"] == "completed"

    # Verify strict light/heavy split: ZERO frames/ directory inside project storage!
    assert (proj_storage / "session_state.json").is_file()
    assert (proj_storage / "points.json").is_file()
    assert (proj_storage / "masks" / "00000" / "0.png").is_file()
    assert (proj_storage / "matting" / "00000" / "0.png").is_file()
    assert (proj_storage / "removal" / "00000.png").is_file()
    assert not (proj_storage / "frames").exists()
    assert (data_dir / "frames_cache" / sid / "frames" / "00000.png").is_file()

    # Frame preview still works cleanly through frames_cache!
    fc, fbytes, fct = _http_bytes(base_url, f"/api/session/frame?session_id={sid}&frame=0&view=seg_edit&token={token}")
    assert fc == 200 and fct == "image/png" and len(fbytes) > 100

    # /api/sessions exposes project-side metadata
    code, listed = _http_json(base_url, "GET", "/api/sessions", token=token)
    assert code == 200
    entry = next(s for s in listed["sessions"] if s["session_id"] == sid)
    assert entry["storage_mode"] == "project"
    assert Path(entry["storage_dir"]) == proj_storage.resolve()

    # POST /api/session/export with omitted output_dir uses default_export_dir
    code, ex = _http_json(base_url, "POST", "/api/session/export", token=token, body={"session_id": sid, "output_type": "matting_matte", "format": "png_seq"})
    assert code == 202
    ex_done = _wait_for_job(base_url, token, ex["job"]["id"])
    assert ex_done["status"] == "completed" and Path(ex_done["result"]["output_dir"]) == proj_export.resolve()
    assert any(proj_export.glob("*.png"))

    # POST /api/session/apply_and_return bumps revision and returns metadata
    prev_rev = int(_http_json(base_url, "GET", f"/api/session/state?session_id={sid}", token=token)[1]["session"]["revision"])
    code, app_ret = _http_json(base_url, "POST", "/api/session/apply_and_return", token=token, body={"session_id": sid, "focus_host": False})
    assert code == 200
    assert app_ret["ok"] is True
    assert app_ret["revision"] > prev_rev
    assert app_ret["storage_mode"] == "project"
    assert Path(app_ret["storage_dir"]) == proj_storage.resolve()
    assert app_ret["focused_host"] is False

    # 2. Unsaved (temp) -> saved (project) migration preserves points, masks & state with zero frames/ copied!
    sid_mig = "sr2-mig0002"
    assert _http_json(base_url, "POST", "/api/session/attach", token=token, body={"session_id": sid_mig, "storage_mode": "temp"})[0] == 200
    code, ml = _http_json(base_url, "POST", "/api/session/load", token=token, body={"session_id": sid_mig, "source_path": "mock://unsaved.mp4"})
    assert code == 202 and _wait_for_job(base_url, token, ml["job"]["id"])["status"] == "completed"
    assert _http_json(base_url, "POST", "/api/session/points/add", token=token, body={"session_id": sid_mig, "frame": 0, "object_id": 0, "positive": True, "x": 80, "y": 80})[0] == 200
    code, mt2 = _http_json(base_url, "POST", "/api/session/track", token=token, body={"session_id": sid_mig, "direction": "full"})
    assert code == 202 and _wait_for_job(base_url, token, mt2["job"]["id"])["status"] == "completed"

    mig_dir = tmp_path / "proj_saved_later" / "YZ_SammieRoto2" / sid_mig
    code, mig_att = _http_json(
        base_url,
        "POST",
        "/api/session/attach",
        token=token,
        body={
            "session_id": sid_mig,
            "project_path": str(tmp_path / "proj_saved_later" / "later.bae"),
            "project_dir": str(tmp_path / "proj_saved_later"),
            "storage_dir": str(mig_dir),
            "storage_mode": "project",
        },
    )
    assert code == 200
    assert mig_att["session"]["storage_mode"] == "project"
    assert len(mig_att["points"]) == 1
    assert (mig_dir / "session_state.json").is_file()
    assert (mig_dir / "points.json").is_file()
    assert (mig_dir / "masks" / "00000" / "0.png").is_file()
    assert not (mig_dir / "frames").exists()
