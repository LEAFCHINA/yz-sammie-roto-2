#!/usr/bin/env bash
set -euo pipefail

# Installer for YZ Sammie roto 2 (.plugin) on macOS Apple Silicon (arm64).
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

SAMMIE_VERSION="2.5.1"
SAMMIE_ZIP_URL="https://github.com/Zarxrax/Sammie-Roto-2/releases/download/v2.5.1/Sammie-Roto.zip"
SAMMIE_ZIP_SIZE=7116934
SAMMIE_ZIP_SHA256="c921688a755581b7b3b12bd27894f082ea344b2bd39f8002f03bd23bed207cbd"

PLUGIN_PATH=""
PLUGINS_ROOT=""
WORKER_DIR=""
WORKER_DIR_EXPLICIT=""
DATA_DIR=""
RUNTIME_DIR=""
MODELS_DIR=""
BACKEND="auto"
SETUP_WORKER=0
MANAGED=0
ASSUME_YES=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --plugin)
            PLUGIN_PATH="$2"
            shift 2
            ;;
        --plugins-dir)
            PLUGINS_ROOT="$2"
            shift 2
            ;;
        --worker)
            WORKER_DIR="$2"
            WORKER_DIR_EXPLICIT=1
            shift 2
            ;;
        --data-dir)
            DATA_DIR="$2"
            shift 2
            ;;
        --runtime)
            RUNTIME_DIR="$2"
            shift 2
            ;;
        --models)
            MODELS_DIR="$2"
            shift 2
            ;;
        --backend)
            BACKEND="$2"
            shift 2
            ;;
        --setup-worker)
            SETUP_WORKER=1
            shift
            ;;
        --managed)
            MANAGED=1
            shift
            ;;
        --yes|-y)
            ASSUME_YES=1
            shift
            ;;
        -h|--help)
            cat <<'EOF'
Usage: ./scripts/install.sh [options]
  --plugin <path>        Path to YZSammieRoto2.plugin bundle (auto-detected if omitted)
  --plugins-dir <path>   Override BAE Plug-ins root dir (defaults to ~/Library/Application Support/BAE/Plug-ins)
  --worker <path>        Path to worker/ directory (defaults to <repo>/worker)
  --data-dir <path>      Override base data dir (defaults to $YZ_SR2_DATA_DIR, YZSammieRoto2, or legacy SammieRoto2 if populated)
  --runtime <path>       Override Sammie-Roto-2 runtime dir
  --models <path>        Override external models directory
  --backend <mode>       auto | macos | cpu (default: auto)
  --setup-worker         Download/verify Sammie-Roto-2 v2.5.1, link checkpoints -> models, and run uv sync (Python 3.12)
  --managed              Copy worker/ into <data_dir>/worker/ (auto-enabled in extracted release zips)
  --yes, -y              Skip interactive confirmation prompt
EOF
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 1
            ;;
    esac
done

case "$BACKEND" in
    auto)
        if [[ "$(uname -s)" == "Darwin" && "$(uname -m)" == "arm64" ]]; then
            RESOLVED_BACKEND="macos"
            GPU_LABEL="Apple Silicon (MPS)"
            SIZE_EST="~1.2 GB"
        else
            RESOLVED_BACKEND="cpu"
            GPU_LABEL="CPU / non-arm64"
            SIZE_EST="~0.6 GB"
        fi
        ;;
    macos)
        RESOLVED_BACKEND="macos"
        GPU_LABEL="Apple Silicon (MPS)"
        SIZE_EST="~1.2 GB"
        ;;
    cpu)
        RESOLVED_BACKEND="cpu"
        GPU_LABEL="CPU (forced)"
        SIZE_EST="~0.6 GB"
        ;;
    *)
        echo "ERROR: Invalid --backend value '$BACKEND' (expected: auto, macos, or cpu)" >&2
        exit 1
        ;;
esac

# Auto-enable managed mode in extracted release packages when --worker is omitted.
if [[ "$MANAGED" -eq 0 && ! -f "$REPO_ROOT/plugin/Cargo.toml" && -z "$WORKER_DIR_EXPLICIT" ]]; then
    MANAGED=1
fi

if [[ -z "$PLUGIN_PATH" ]]; then
    if [[ -d "$REPO_ROOT/YZSammieRoto2.plugin" ]]; then
        PLUGIN_PATH="$REPO_ROOT/YZSammieRoto2.plugin"
    elif [[ -d "$REPO_ROOT/dist/YZSammieRoto2.plugin" ]]; then
        PLUGIN_PATH="$REPO_ROOT/dist/YZSammieRoto2.plugin"
    else
        echo "ERROR: YZSammieRoto2.plugin not found. Extract the release zip or run ./scripts/package_macos.sh first." >&2
        exit 1
    fi
fi
if [[ ! -d "$PLUGIN_PATH" ]]; then
    echo "ERROR: Plugin bundle does not exist: $PLUGIN_PATH" >&2
    exit 1
fi

if [[ -z "$WORKER_DIR" ]]; then
    WORKER_DIR="$REPO_ROOT/worker"
fi
if [[ ! -d "$WORKER_DIR" ]]; then
    echo "ERROR: Worker directory not found: $WORKER_DIR" >&2
    exit 1
fi
SOURCE_WORKER_DIR="$(cd "$WORKER_DIR" && pwd)"

has_populated_data_dir() {
    local d="$1"
    [[ -d "$d" ]] && { [[ -e "$d/config.json" ]] || [[ -e "$d/models" ]] || [[ -e "$d/runtime" ]]; }
}

REUSED_LEGACY=0
if [[ -z "$DATA_DIR" ]]; then
    if [[ -n "${YZ_SR2_DATA_DIR:-}" ]]; then
        DATA_DIR="$YZ_SR2_DATA_DIR"
    else
        BAE_BASE="$HOME/Library/Application Support/BAE"
        NEW_DATA_DIR="$BAE_BASE/YZSammieRoto2"
        LEGACY_DATA_DIR="$BAE_BASE/SammieRoto2"
        if has_populated_data_dir "$NEW_DATA_DIR"; then
            DATA_DIR="$NEW_DATA_DIR"
        elif has_populated_data_dir "$LEGACY_DATA_DIR"; then
            DATA_DIR="$LEGACY_DATA_DIR"
            REUSED_LEGACY=1
        else
            DATA_DIR="$NEW_DATA_DIR"
        fi
    fi
fi

if [[ -z "$PLUGINS_ROOT" ]]; then
    PLUGINS_ROOT="$HOME/Library/Application Support/BAE/Plug-ins"
fi
PLUGIN_DEST_DIR="$PLUGINS_ROOT/YZSammieRoto2"
DEST_PLUGIN="$PLUGIN_DEST_DIR/YZSammieRoto2.plugin"
LEGACY_PLUGIN_DIR="$PLUGINS_ROOT/SammieRoto2"
CONFIG_PATH="$DATA_DIR/config.json"

read -r EFFECTIVE_RUNTIME EFFECTIVE_MODELS < <(/usr/bin/python3 - "$CONFIG_PATH" "$DATA_DIR" "$RUNTIME_DIR" "$MODELS_DIR" <<'PY'
import json
import sys
from pathlib import Path

config_path = Path(sys.argv[1])
data_dir = Path(sys.argv[2])
req_runtime = sys.argv[3].strip()
req_models = sys.argv[4].strip()

existing = {}
if config_path.exists():
    try:
        loaded = json.loads(config_path.read_text(encoding="utf-8"))
        if isinstance(loaded, dict):
            existing = loaded
    except Exception:
        existing = {}

runtime_dir = req_runtime or str(existing.get("runtime_dir") or (data_dir / "runtime" / "Sammie-Roto-2"))
models_dir = req_models or str(existing.get("models_dir") or (data_dir / "models"))
print(f"{runtime_dir}\t{models_dir}")
PY
)

TARGET_WORKER_DIR="$SOURCE_WORKER_DIR"
if [[ "$MANAGED" -eq 1 ]]; then
    TARGET_WORKER_DIR="$DATA_DIR/worker"
fi

find_uv() {
    if command -v uv >/dev/null 2>&1; then
        command -v uv
        return 0
    fi
    for cand in "$HOME/.local/bin/uv" "$HOME/.cargo/bin/uv"; do
        if [[ -x "$cand" ]]; then
            echo "$cand"
            return 0
        fi
    done
    return 1
}

UV_BIN="$(find_uv || true)"

# Show transparent bilingual summary & ask confirmation BEFORE any network download or file mutation.
if [[ "$SETUP_WORKER" -eq 1 && "$ASSUME_YES" -eq 0 ]]; then
    echo "----------------------------------------------------------------------------"
    echo " Installation Plan / 安装计划确认"
    echo "----------------------------------------------------------------------------"
    echo "  Plug-in path / 插件安装路径    : $DEST_PLUGIN"
    if [[ "$MANAGED" -eq 1 ]]; then
        echo "  Managed worker / 托管工作目录  : $TARGET_WORKER_DIR (safe to delete zip afterwards / 装完可删压缩包)"
    else
        echo "  Worker dir / 工作目录          : $TARGET_WORKER_DIR (dev repo mode / 开发目录模式)"
    fi
    echo "  Runtime dir / 运行时目录       : $EFFECTIVE_RUNTIME"
    echo "  Models dir / 模型目录          : $EFFECTIVE_MODELS"
    echo "  Detected device / 检测到设备   : $GPU_LABEL"
    echo "  PyTorch backend / 推理后端     : $RESOLVED_BACKEND (estimated download / 预计下载: $SIZE_EST)"
    if [[ "$RESOLVED_BACKEND" == "cpu" ]]; then
        echo "  [WARNING] CPU inference is much slower than Apple Silicon MPS / CPU 推理速度明显较慢。"
    fi
    if [[ -n "$UV_BIN" ]]; then
        echo "  uv tool / 环境工具             : Found ($UV_BIN)"
    else
        echo "  uv tool / 环境工具             : Missing -- will install via https://astral.sh/uv/install.sh"
        echo "                                   未检测到，将通过官方脚本自动安装 uv"
    fi
    echo "  Upstream runtime / 上游运行时  : Sammie-Roto-2 v${SAMMIE_VERSION} (~7.1 MB, SHA-256 verified)"
    echo ""
    echo "  Promise / 说明："
    echo "   - NEVER modifies your system global Python / 绝不修改系统全局 Python。"
    echo "   - Does NOT pre-download AI model weights / 不会预下载任何 AI 模型权重（按需在工作台内下载）。"
    if [[ "$REUSED_LEGACY" -eq 1 ]]; then
        echo "   - Reusing legacy data dir to preserve models/runtime / 自动沿用旧数据目录保留已有模型与环境。"
    fi
    echo "----------------------------------------------------------------------------"
    echo -n "Proceed with installation? / 是否继续安装？ [Y/n]: "
    read -r REPLY || REPLY=""
    case "$REPLY" in
        n|N|no|NO)
            echo "Installation cancelled by user (zero downloads, no files changed) / 用户已取消安装（未执行任何下载或修改）。"
            exit 0
            ;;
    esac
    echo ""
fi

if [[ "$REUSED_LEGACY" -eq 1 ]]; then
    echo "Info: Reusing existing legacy data directory to preserve models/runtime: $DATA_DIR"
fi

if pgrep -x "bae" >/dev/null 2>&1 || pgrep -x "bae-aex-runner" >/dev/null 2>&1; then
    echo "WARNING: BAE or bae-aex-runner appears to be running. Close BAE before updating if the plug-in stays loaded." >&2
fi

if [[ -d "$LEGACY_PLUGIN_DIR" ]]; then
    if [[ -e "$LEGACY_PLUGIN_DIR/SammieRoto2.plugin" || -e "$LEGACY_PLUGIN_DIR/YZSammieRoto2.plugin" ]]; then
        echo "Removing legacy plug-in folder to avoid duplicate Match Name YZ_SammieRoto2: $LEGACY_PLUGIN_DIR"
        rm -rf "$LEGACY_PLUGIN_DIR"
    else
        rmdir "$LEGACY_PLUGIN_DIR" 2>/dev/null || true
    fi
fi

mkdir -p "$PLUGIN_DEST_DIR" "$DATA_DIR"
rm -rf "$DEST_PLUGIN"
ditto "$PLUGIN_PATH" "$DEST_PLUGIN"
xattr -cr "$DEST_PLUGIN" 2>/dev/null || true

if [[ "$MANAGED" -eq 1 ]]; then
    /usr/bin/python3 - "$SOURCE_WORKER_DIR" "$TARGET_WORKER_DIR" <<'PY'
import shutil
import sys
from pathlib import Path

src = Path(sys.argv[1]).resolve()
dst = Path(sys.argv[2]).resolve()
dst.mkdir(parents=True, exist_ok=True)
if src == dst:
    print(f"Managed worker directory already matches source: {dst}")
    raise SystemExit(0)

skip_dirs = {".venv", "__pycache__", ".pytest_cache", "tests", "models", "runtime", "sessions", "dist", "build"}
skip_exts = {".log", ".part", ".pt", ".pth", ".safetensors", ".onnx", ".pyc"}
skip_names = {"daemon.json", "config.json", "daemon.lock", "license_consent.json"}

for item in src.rglob("*"):
    if not item.is_file():
        continue
    rel = item.relative_to(src)
    if any(part in skip_dirs for part in rel.parts):
        continue
    if item.suffix.lower() in skip_exts:
        continue
    if item.name.lower() in skip_names:
        continue
    target = dst / rel
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(item, target)
print(f"Copied managed worker/ (existing .venv preserved) : {dst}")
PY
fi

# Write UTF-8 config.json while preserving existing consent/custom directories when present.
/usr/bin/python3 - "$CONFIG_PATH" "$TARGET_WORKER_DIR" "$DATA_DIR" "$EFFECTIVE_RUNTIME" "$EFFECTIVE_MODELS" "$RESOLVED_BACKEND" <<'PY'
import json
import sys
from pathlib import Path

config_path = Path(sys.argv[1])
worker_dir = sys.argv[2]
data_dir = Path(sys.argv[3])
runtime_dir = sys.argv[4]
models_dir = sys.argv[5]
backend = sys.argv[6]

existing = {}
if config_path.exists():
    try:
        loaded = json.loads(config_path.read_text(encoding="utf-8"))
        if isinstance(loaded, dict):
            existing = loaded
    except Exception:
        existing = {}

sessions_dir = str(existing.get("sessions_dir") or (data_dir / "sessions"))
licenses = {
    "s-lab-1.0": False,
    "cc-by-nc-4.0": False,
    "stability-community": False,
}
prev_lic = existing.get("accepted_nc_licenses")
if isinstance(prev_lic, dict):
    for k in list(licenses.keys()):
        if isinstance(prev_lic.get(k), bool):
            licenses[k] = prev_lic[k]

cfg = {
    "version": 1,
    "worker_dir": worker_dir,
    "runtime_dir": runtime_dir,
    "models_dir": models_dir,
    "sessions_dir": sessions_dir,
    "backend": backend,
    "accepted_nc_licenses": licenses,
}
config_path.write_text(json.dumps(cfg, indent=2) + "\n", encoding="utf-8")
PY

mkdir -p "$EFFECTIVE_MODELS" "$DATA_DIR/sessions"

if [[ "$SETUP_WORKER" -eq 1 ]]; then
    if [[ -z "$UV_BIN" ]]; then
        echo "Installing uv via official installer (https://astral.sh/uv/install.sh) ..."
        curl -LsSf https://astral.sh/uv/install.sh | sh
        export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
        UV_BIN="$(find_uv || true)"
        if [[ -z "$UV_BIN" ]]; then
            echo "ERROR: uv installation completed but uv binary was not found on PATH." >&2
            exit 1
        fi
    fi

    BOOTSTRAP_RAN=0
    if [[ -f "$TARGET_WORKER_DIR/sr2_worker/bootstrap.py" ]]; then
        HELP_OUT="$(PYTHONPATH="$TARGET_WORKER_DIR" "$UV_BIN" run --no-project --python 3.12 python -m sr2_worker.bootstrap --help 2>/dev/null || true)"
        if [[ "$HELP_OUT" == *"--runtime-dir"* && "$HELP_OUT" == *"--models-dir"* && "$HELP_OUT" == *"--backend"* ]]; then
            echo "Running worker/sr2_worker/bootstrap.py ..."
            PYTHONPATH="$TARGET_WORKER_DIR" "$UV_BIN" run --no-project --python 3.12 python -m sr2_worker.bootstrap \
                --runtime-dir "$EFFECTIVE_RUNTIME" \
                --models-dir "$EFFECTIVE_MODELS" \
                --backend "$RESOLVED_BACKEND"
            BOOTSTRAP_RAN=1
        fi
    fi

    if [[ "$BOOTSTRAP_RAN" -eq 0 ]]; then
        if [[ ! -f "$EFFECTIVE_RUNTIME/pyproject.toml" ]]; then
            TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/yz-sr2-bootstrap.XXXXXX")"
            trap '[[ -n "${TMP_DIR:-}" ]] && rm -rf "$TMP_DIR"' EXIT
            ZIP_FILE="$TMP_DIR/Sammie-Roto.zip"
            echo "Downloading Sammie-Roto-2 v${SAMMIE_VERSION} (${SAMMIE_ZIP_SIZE} bytes) ..."
            curl -fSL "$SAMMIE_ZIP_URL" -o "$ZIP_FILE"

            /usr/bin/python3 - "$ZIP_FILE" "$SAMMIE_ZIP_SIZE" "$SAMMIE_ZIP_SHA256" "$EFFECTIVE_RUNTIME" <<'PY'
import hashlib
import shutil
import sys
import zipfile
from pathlib import Path

zip_path = Path(sys.argv[1])
expected_size = int(sys.argv[2])
expected_sha = sys.argv[3].lower()
runtime_dir = Path(sys.argv[4])

actual_size = zip_path.stat().st_size
if actual_size != expected_size:
    raise SystemExit(f"Archive size mismatch: expected {expected_size}, got {actual_size}")

h = hashlib.sha256()
with zip_path.open("rb") as f:
    for chunk in iter(lambda: f.read(1024 * 1024), b""):
        h.update(chunk)
actual_sha = h.hexdigest().lower()
if actual_sha != expected_sha:
    raise SystemExit(f"SHA-256 mismatch: expected {expected_sha}, got {actual_sha}")
print(f"Verified SHA-256: {actual_sha}")

extract_tmp = zip_path.parent / "extract"
with zipfile.ZipFile(zip_path, "r") as zf:
    zf.extractall(extract_tmp)

src_root = extract_tmp / "Sammie-Roto-2"
if not (src_root / "pyproject.toml").is_file():
    matches = list(extract_tmp.rglob("pyproject.toml"))
    if not matches:
        raise SystemExit("Could not locate pyproject.toml inside Sammie-Roto.zip")
    src_root = matches[0].parent

runtime_dir.parent.mkdir(parents=True, exist_ok=True)
runtime_dir.mkdir(parents=True, exist_ok=True)
for item in src_root.iterdir():
    if item.name == ".venv":
        continue
    dst = runtime_dir / item.name
    if dst.exists() or dst.is_symlink():
        if dst.is_dir() and not dst.is_symlink():
            shutil.rmtree(dst)
        else:
            dst.unlink()
    shutil.move(str(item), str(dst))
PY
        else
            echo "Sammie-Roto-2 runtime already extracted (existing .venv preserved): $EFFECTIVE_RUNTIME"
        fi

        # Move checkpoints/ -> checkpoints_dist/, seed missing config JSONs + smoothing model into models_dir, symlink checkpoints -> models_dir.
        /usr/bin/python3 - "$EFFECTIVE_RUNTIME" "$EFFECTIVE_MODELS" <<'PY'
import os
import shutil
import sys
import time
from pathlib import Path

runtime_dir = Path(sys.argv[1])
models_dir = Path(sys.argv[2])
models_dir.mkdir(parents=True, exist_ok=True)

ckpt = runtime_dir / "checkpoints"
ckpt_dist = runtime_dir / "checkpoints_dist"

def seed_missing(src: Path, dst: Path) -> None:
    if not src.is_dir():
        return
    for item in src.rglob("*"):
        if not item.is_file():
            continue
        rel = item.relative_to(src)
        target = dst / rel
        if not target.exists():
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(item, target)

if ckpt.is_symlink():
    if os.path.realpath(ckpt) != os.path.realpath(models_dir):
        ckpt.unlink()
elif ckpt.exists():
    if not ckpt_dist.exists():
        ckpt.rename(ckpt_dist)
    else:
        seed_missing(ckpt, models_dir)
        backup = runtime_dir / f"checkpoints_old_{int(time.time())}"
        ckpt.rename(backup)
        print(f"Moved existing checkpoints directory to: {backup}")

seed_missing(ckpt_dist, models_dir)

if not ckpt.exists() and not ckpt.is_symlink():
    os.symlink(str(models_dir), str(ckpt))
print(f"Linked checkpoints symlink: {ckpt} -> {models_dir}")
PY

        echo "Creating/syncing isolated Python 3.12 uv venv (extra: $RESOLVED_BACKEND) in $EFFECTIVE_RUNTIME ..."
        (cd "$EFFECTIVE_RUNTIME" && "$UV_BIN" sync --frozen --python 3.12 --extra "$RESOLVED_BACKEND")
    fi
fi

echo ""
echo "Installed YZ Sammie roto 2 : $DEST_PLUGIN"
echo "Wrote config               : $CONFIG_PATH"
echo "Worker directory           : $TARGET_WORKER_DIR"
echo "Runtime directory          : $EFFECTIVE_RUNTIME"
echo "Models directory           : $EFFECTIVE_MODELS"
echo "Selected backend           : $RESOLVED_BACKEND"
if [[ "$MANAGED" -eq 1 ]]; then
    echo ""
    echo "============================================================================"
    echo " 现在可以安全删除下载的压缩包和解压文件夹"
    echo " You can now safely delete the downloaded ZIP and extracted folder."
    echo "============================================================================"
fi
if [[ ! -x "$EFFECTIVE_RUNTIME/.venv/bin/python3" ]]; then
    echo ""
    echo "Next step -- set up the pinned Sammie-Roto-2 v${SAMMIE_VERSION} Python 3.12 runtime:"
    echo "  Double-click Install.command  OR run: ./scripts/install.sh --setup-worker --backend $RESOLVED_BACKEND"
fi
echo ""
echo "Restart BAE or click 'Search Again' in Preferences > Plug-in & Script Folders."
echo "Find the effect under: Effect > YZ Tools > YZ Sammie roto 2"
