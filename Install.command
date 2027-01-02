#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "============================================================================"
echo " YZ Sammie roto 2 - One-Click Installer / 一键安装程序 (macOS)"
echo "============================================================================"
echo ""

# Best-effort Gatekeeper quarantine cleanup for downloaded zip contents.
xattr -cr "$SCRIPT_DIR" 2>/dev/null || true
chmod +x "$SCRIPT_DIR/scripts/install.sh" "$SCRIPT_DIR/scripts/uninstall.sh" 2>/dev/null || true

set +e
"$SCRIPT_DIR/scripts/install.sh" --setup-worker --managed "$@"
EXIT_CODE=$?
set -e

echo ""
if [[ "$EXIT_CODE" -eq 0 ]]; then
    echo "[OK] Done / 执行完成。"
else
    echo "[ERROR] Installer exited with code $EXIT_CODE / 安装未完成（退出码 $EXIT_CODE）。"
fi

if [[ -t 0 ]]; then
    echo ""
    echo -n "Press Enter to close / 按回车键关闭窗口..."
    read -r _ || true
fi
exit "$EXIT_CODE"
