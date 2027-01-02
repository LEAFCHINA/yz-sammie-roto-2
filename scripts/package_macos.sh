#!/usr/bin/env bash
set -euo pipefail

# Build, ad-hoc sign, leak-scan, and package YZ Sammie roto 2 for macOS Apple Silicon (arm64).
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

CARGO_TOML="$REPO_ROOT/plugin/Cargo.toml"
if [[ -n "${1:-}" ]]; then
    VERSION="$1"
else
    VERSION="$(/usr/bin/python3 - "$CARGO_TOML" <<'PY'
import sys, tomllib
with open(sys.argv[1], "rb") as f:
    print(tomllib.load(f)["package"]["version"])
PY
)"
fi
OUTPUT_DIR="${2:-$REPO_ROOT/dist}"

TARGET="aarch64-apple-darwin"
CARGO_HOME_EFF="${CARGO_HOME:-$HOME/.cargo}"
RUSTUP_HOME_EFF="${RUSTUP_HOME:-$HOME/.rustup}"

# Put $HOME first so more specific prefixes ($CARGO_HOME, $RUSTUP_HOME, $REPO_ROOT) win.
# Use 0x1f separator in CARGO_ENCODED_RUSTFLAGS so paths containing spaces remap cleanly.
# Set Mach-O LC_ID_DYLIB via -install_name so the build-dir absolute path is never embedded.
REMAP_FLAGS=(
    "--remap-path-prefix=$HOME=/user"
    "--remap-path-prefix=$CARGO_HOME_EFF=/cargo"
    "--remap-path-prefix=$RUSTUP_HOME_EFF=/rustup"
    "--remap-path-prefix=$REPO_ROOT=/src"
    "-C"
    "link-arg=-Wl,-install_name,@rpath/YZSammieRoto2"
)
IFS=$'\x1f'
ENCODED_FLAGS="${REMAP_FLAGS[*]}"
unset IFS
C_PREFIX_FLAGS="-ffile-prefix-map=$HOME=/user -ffile-prefix-map=$CARGO_HOME_EFF=/cargo -ffile-prefix-map=$RUSTUP_HOME_EFF=/rustup -ffile-prefix-map=$REPO_ROOT=/src"

echo "=== Building libsammie_roto_2.dylib ($TARGET, v$VERSION) ==="
env -u RUSTFLAGS \
    CARGO_ENCODED_RUSTFLAGS="$ENCODED_FLAGS" \
    CFLAGS="${CFLAGS:-} $C_PREFIX_FLAGS" \
    cargo build --manifest-path "$CARGO_TOML" --release --target "$TARGET" --lib

echo "=== Generating Classic Carbon .rsrc PiPL ==="
PKG_NAME="YZ-Sammie-Roto-2-v${VERSION}-macos-arm64"
STAGE="$OUTPUT_DIR/$PKG_NAME"
ZIP_PATH="$OUTPUT_DIR/${PKG_NAME}.zip"
SHA_PATH="${ZIP_PATH}.sha256"

rm -rf "$STAGE" "$ZIP_PATH" "$SHA_PATH"
mkdir -p "$STAGE"

BUNDLE="$STAGE/YZSammieRoto2.plugin"
CONTENTS="$BUNDLE/Contents"
mkdir -p "$CONTENTS/MacOS" "$CONTENTS/Resources"

cargo run --manifest-path "$CARGO_TOML" --release --bin gen_macos_rsrc -- \
    "$CONTENTS/Resources/YZSammieRoto2.rsrc"

DYLIB="$REPO_ROOT/plugin/target/$TARGET/release/libsammie_roto_2.dylib"
cp "$DYLIB" "$CONTENTS/MacOS/YZSammieRoto2"
chmod 755 "$CONTENTS/MacOS/YZSammieRoto2"

# PkgInfo: exact 8 bytes (AE effect package type + creator), no trailing newline.
printf 'eFKTFXTC' > "$CONTENTS/PkgInfo"

# Info.plist: strictly free of com.adobe.* identifiers.
cat > "$CONTENTS/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>YZ Sammie roto 2</string>
    <key>CFBundleExecutable</key>
    <string>YZSammieRoto2</string>
    <key>CFBundleIdentifier</key>
    <string>tools.yz.sammie-roto-2</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>YZ Sammie roto 2</string>
    <key>CFBundlePackageType</key>
    <string>eFKT</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleSignature</key>
    <string>FXTC</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

echo "=== Ad-hoc signing bundle (no hardened runtime for BAE compatibility) ==="
codesign --force --deep --sign - "$BUNDLE"
codesign --verify --deep --strict "$BUNDLE"

# Copy docs and installer.
for doc in README.md LICENSE NOTICE.md THIRD_PARTY_NOTICES.md protocol.md; do
    if [[ -f "$REPO_ROOT/$doc" ]]; then
        cp "$REPO_ROOT/$doc" "$STAGE/$doc"
    fi
done
if [[ -f "$REPO_ROOT/docs/USAGE_GUIDE.md" ]]; then
    mkdir -p "$STAGE/docs"
    cp "$REPO_ROOT/docs/USAGE_GUIDE.md" "$STAGE/docs/USAGE_GUIDE.md"
fi
if [[ -d "$REPO_ROOT/docs/images" ]]; then
    mkdir -p "$STAGE/docs/images"
    cp "$REPO_ROOT/docs/images/"* "$STAGE/docs/images/" 2>/dev/null || true
fi
for cmd_file in Install.command Uninstall.command; do
    if [[ ! -f "$REPO_ROOT/$cmd_file" ]]; then
        echo "ERROR: Missing root launcher: $REPO_ROOT/$cmd_file" >&2
        exit 1
    fi
    cp "$REPO_ROOT/$cmd_file" "$STAGE/$cmd_file"
    chmod 0755 "$STAGE/$cmd_file"
done
mkdir -p "$STAGE/scripts"
for sh_file in install.sh uninstall.sh; do
    if [[ ! -f "$REPO_ROOT/scripts/$sh_file" ]]; then
        echo "ERROR: Missing script: $REPO_ROOT/scripts/$sh_file" >&2
        exit 1
    fi
    cp "$REPO_ROOT/scripts/$sh_file" "$STAGE/scripts/$sh_file"
    chmod 0755 "$STAGE/scripts/$sh_file"
done

# Enforce pure LF (CR=0) and executable bits on staged .sh and .command files.
/usr/bin/python3 - "$STAGE" <<'PY'
import stat
import sys
from pathlib import Path

stage = Path(sys.argv[1])
for name in ("Install.command", "Uninstall.command", "scripts/install.sh", "scripts/uninstall.sh"):
    p = stage / name
    data = p.read_bytes()
    if b"\r" in data:
        raise SystemExit(f"ERROR: CR byte found in {name} (must be pure LF)")
    mode = p.stat().st_mode
    if (mode & 0o111) != 0o111:
        raise SystemExit(f"ERROR: {name} is not executable (mode {oct(stat.S_IMODE(mode))})")
PY

# Copy worker source without venvs, caches, logs, runtime, models, sessions, or weights.
/usr/bin/python3 - "$REPO_ROOT/worker" "$STAGE/worker" <<'PY'
import shutil
import sys
from pathlib import Path

src = Path(sys.argv[1])
dst = Path(sys.argv[2])
if not src.is_dir():
    raise SystemExit(0)

skip_dirs = {".venv", "target", "dist", "build", "runtime", "models", "sessions", "__pycache__", ".pytest_cache"}
skip_exts = {".pt", ".pth", ".safetensors", ".onnx", ".engine", ".pdb", ".pyc", ".log", ".part"}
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
PY

echo "=== Running bundle sanity, leak & weight hygiene scan ==="
/usr/bin/python3 - "$STAGE" <<'PY'
import os
import sys
from pathlib import Path

stage = Path(sys.argv[1])
bundle = stage / "YZSammieRoto2.plugin"
macho = bundle / "Contents" / "MacOS" / "YZSammieRoto2"
rsrc = bundle / "Contents" / "Resources" / "YZSammieRoto2.rsrc"
plist = bundle / "Contents" / "Info.plist"
pkginfo = bundle / "Contents" / "PkgInfo"

errors = []

if not macho.is_file():
    errors.append("missing Contents/MacOS/YZSammieRoto2")
else:
    mb = macho.read_bytes()
    if b"EffectMain" not in mb:
        errors.append("missing required export symbol b'EffectMain' in Mach-O binary")

if not rsrc.is_file():
    errors.append("missing Contents/Resources/YZSammieRoto2.rsrc")
else:
    rb = rsrc.read_bytes()
    for req in (b"8BIM", b"YZ_SammieRoto2", b"EffectMain"):
        if req not in rb:
            errors.append(f"missing required marker {req!r} in Carbon .rsrc PiPL")

if not pkginfo.is_file() or pkginfo.read_bytes() != b"eFKTFXTC":
    errors.append("Contents/PkgInfo must be exact 8 bytes 'eFKTFXTC'")

if not plist.is_file():
    errors.append("missing Contents/Info.plist")

forbidden_exts = {".pt", ".pth", ".safetensors", ".onnx", ".engine", ".pdb", ".log", ".part"}
global_forbidden_bytes = [
    b"/Users/runner",
    b"sammie_roto_2.pdb",
]
for env_key in ("USER", "USERNAME"):
    val = os.environ.get(env_key, "").strip()
    if len(val) >= 3 and val.lower() not in {"runner", "admin", "root", "user"}:
        global_forbidden_bytes.append(val.encode("utf-8"))

bundle_only_bytes = [b"com.adobe.", b".pdb"]

for p in stage.rglob("*"):
    if not p.is_file():
        continue
    rel = p.relative_to(stage)
    if p.suffix.lower() in forbidden_exts:
        errors.append(f"forbidden file extension: {rel}")
        continue
    data = p.read_bytes()
    low_ascii = data.lower()
    low_utf16_even = data.decode("utf-16le", errors="ignore").lower()
    low_utf16_odd = data[1:].decode("utf-16le", errors="ignore").lower()
    patterns = list(global_forbidden_bytes)
    if bundle in p.parents:
        patterns.extend(bundle_only_bytes)
    for pat in patterns:
        pat_low = pat.lower()
        if pat_low in low_ascii:
            errors.append(f"forbidden ASCII/UTF-8 pattern {pat!r} in {rel}")
        pat_str = pat.decode("utf-8", errors="ignore").lower()
        if pat_str and (pat_str in low_utf16_even or pat_str in low_utf16_odd):
            errors.append(f"forbidden UTF-16LE pattern {pat!r} in {rel}")

if errors:
    for e in errors:
        print(f"LEAK CHECK FAILED: {e}", file=sys.stderr)
    sys.exit(1)
print("Bundle sanity & leak scan passed (ASCII + UTF-16LE, 0 hits).")
PY

echo "=== Archiving with ditto (preserves macOS executable bits & signature) ==="
ditto -c -k --keepParent "$STAGE" "$ZIP_PATH"
(cd "$OUTPUT_DIR" && shasum -a 256 "$(basename "$ZIP_PATH")" > "$(basename "$SHA_PATH")")

echo "Packaged release : $ZIP_PATH"
echo "SHA256 file      : $SHA_PATH"
cat "$SHA_PATH"
