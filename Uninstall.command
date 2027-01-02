#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "============================================================================"
echo " YZ Sammie roto 2 - Uninstaller / 卸载程序 (macOS)"
echo "============================================================================"
echo ""

xattr -cr "$SCRIPT_DIR" 2>/dev/null || true
chmod +x "$SCRIPT_DIR/scripts/uninstall.sh" 2>/dev/null || true

set +e
"$SCRIPT_DIR/scripts/uninstall.sh" "$@"
EXIT_CODE=$?
set -e

echo ""
if [[ "$EXIT_CODE" -eq 0 ]]; then
    echo "[OK] Done / 卸载流程完成。"
else
    echo "[ERROR] Uninstaller exited with code $EXIT_CODE / 卸载未完成（退出码 $EXIT_CODE）。"
fi

if [[ -t 0 ]]; then
    echo ""
    echo -n "Press Enter to close / 按回车键关闭窗口..."
    read -r _ || true
fi
exit "$EXIT_CODE"
