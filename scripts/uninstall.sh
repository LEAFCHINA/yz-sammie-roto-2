#!/usr/bin/env bash
set -euo pipefail

# Safe uninstaller for YZ Sammie roto 2 on macOS (preserves models/ by default).
PLUGINS_ROOT=""
DATA_DIR=""
REMOVE_MODELS=0
ASSUME_YES=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --plugins-dir)
            PLUGINS_ROOT="$2"
            shift 2
            ;;
        --data-dir)
            DATA_DIR="$2"
            shift 2
            ;;
        --remove-models)
            REMOVE_MODELS=1
            shift
            ;;
        --yes|-y)
            ASSUME_YES=1
            shift
            ;;
        -h|--help)
            cat <<'EOF'
Usage: ./scripts/uninstall.sh [options]
  --plugins-dir <path>   Override BAE Plug-ins root dir (defaults to ~/Library/Application Support/BAE/Plug-ins)
  --data-dir <path>      Override base data dir
  --remove-models        Also delete downloaded AI models under <data_dir>/models/
  --yes, -y              Non-interactive mode (keeps models/ unless --remove-models is also passed)
EOF
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 1
            ;;
    esac
done

has_populated_data_dir() {
    local d="$1"
    [[ -d "$d" ]] && { [[ -e "$d/config.json" ]] || [[ -e "$d/models" ]] || [[ -e "$d/runtime" ]] || [[ -e "$d/worker" ]]; }
}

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
        else
            DATA_DIR="$NEW_DATA_DIR"
        fi
    fi
fi

if [[ -z "$PLUGINS_ROOT" ]]; then
    PLUGINS_ROOT="$HOME/Library/Application Support/BAE/Plug-ins"
fi

TARGET_PLUGIN_DIR="$PLUGINS_ROOT/YZSammieRoto2"
LEGACY_PLUGIN_DIR="$PLUGINS_ROOT/SammieRoto2"
WORKER_DIR="$DATA_DIR/worker"
RUNTIME_DIR="$DATA_DIR/runtime"
FRAMES_CACHE_DIR="$DATA_DIR/frames_cache"
MODELS_DIR="$DATA_DIR/models"
DAEMON_JSON="$DATA_DIR/daemon.json"

echo "Target plug-in dir / 插件目录 : $TARGET_PLUGIN_DIR"
echo "Target data dir / 数据目录    : $DATA_DIR"
echo ""

# Gracefully stop ONLY running YZ Sammie roto 2 daemon (never kill BAE).
if [[ -f "$DAEMON_JSON" ]]; then
    /usr/bin/python3 - "$DAEMON_JSON" <<'PY' || true
import json
import os
import sys
import time
import urllib.request
from pathlib import Path

p = Path(sys.argv[1])
try:
    info = json.loads(p.read_text(encoding="utf-8"))
except Exception:
    sys.exit(0)

host = str(info.get("host") or "127.0.0.1")
port = info.get("port")
token = info.get("token")
pid = info.get("pid")
if host not in ("127.0.0.1", "localhost") or not port or not token:
    sys.exit(0)

print(f"Stopping YZ Sammie roto 2 daemon (port {port}, pid {pid}) / 正在优雅停止守护进程...")
req = urllib.request.Request(
    f"http://127.0.0.1:{port}/shutdown",
    data=b"{}",
    method="POST",
    headers={"X-YZSR-Token": str(token), "Content-Type": "application/json"},
)
try:
    urllib.request.urlopen(req, timeout=3).read()
except Exception:
    pass

if isinstance(pid, int) and pid > 0:
    deadline = time.monotonic() + 5.0
    while time.monotonic() < deadline:
        try:
            os.kill(pid, 0)
        except OSError:
            break
        time.sleep(0.15)
PY
fi

# Unlink checkpoints symlink(s) BEFORE deleting runtime/ so models/ is NEVER touched.
for ckpt in "$RUNTIME_DIR/Sammie-Roto-2/checkpoints" "$RUNTIME_DIR/checkpoints"; do
    if [[ -L "$ckpt" ]]; then
        echo "Unlinking symlink safely (preserving models/): $ckpt"
        rm -f "$ckpt"
        if [[ -L "$ckpt" || -e "$ckpt" ]]; then
            echo "ERROR: Failed to unlink symlink '$ckpt'. Aborting to protect models/." >&2
            exit 1
        fi
    fi
done
if [[ -d "$RUNTIME_DIR" ]]; then
    while IFS= read -r -d '' link_path; do
        rm -f "$link_path"
        if [[ -L "$link_path" ]]; then
            echo "ERROR: Failed to unlink symlink '$link_path'. Aborting." >&2
            exit 1
        fi
    done < <(find "$RUNTIME_DIR" -type l -print0 2>/dev/null || true)
fi

if [[ -d "$TARGET_PLUGIN_DIR" ]]; then
    rm -rf "$TARGET_PLUGIN_DIR"
    echo "Removed plug-in folder / 已移除插件目录: $TARGET_PLUGIN_DIR"
fi
if [[ -d "$LEGACY_PLUGIN_DIR" ]]; then
    rm -rf "$LEGACY_PLUGIN_DIR"
    echo "Removed legacy plug-in folder / 已移除旧插件目录: $LEGACY_PLUGIN_DIR"
fi

for d in "$WORKER_DIR" "$RUNTIME_DIR" "$FRAMES_CACHE_DIR"; do
    if [[ -d "$d" ]]; then
        rm -rf "$d"
        echo "Removed / 已删除: $d"
    fi
done
for fname in config.json daemon.json daemon.lock plugin.log daemon.log; do
    fpath="$DATA_DIR/$fname"
    if [[ -f "$fpath" ]]; then
        rm -f "$fpath"
        echo "Removed / 已删除: $fpath"
    fi
done

if [[ -d "$MODELS_DIR" ]]; then
    MODELS_SIZE="$(du -sh "$MODELS_DIR" 2>/dev/null | awk '{print $1}' || echo "?")"
    DO_DELETE="$REMOVE_MODELS"
    if [[ "$DO_DELETE" -eq 0 && "$ASSUME_YES" -eq 0 ]]; then
        echo ""
        echo "Downloaded AI models folder / 已下载的 AI 模型目录: $MODELS_DIR ($MODELS_SIZE)"
        echo -n "Also delete downloaded AI models? / 是否同时删除已下载的模型权重？ [y/N]: "
        read -r REPLY || REPLY=""
        case "$REPLY" in
            y|Y|yes|YES)
                DO_DELETE=1
                ;;
        esac
    fi
    if [[ "$DO_DELETE" -eq 1 ]]; then
        rm -rf "$MODELS_DIR"
        echo "Removed models / 已删除模型目录: $MODELS_DIR"
    else
        echo "Preserved models / 已保留模型目录（重新安装免重下）: $MODELS_DIR ($MODELS_SIZE)"
    fi
fi

if [[ -d "$DATA_DIR" ]]; then
    rmdir "$DATA_DIR" 2>/dev/null && echo "Removed empty data dir / 已删除空数据目录: $DATA_DIR" || true
fi

echo ""
echo "Uninstall complete / 卸载完成。"
