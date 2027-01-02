[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$OutputDir = ""
)

$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $RepoRoot "dist"
}

$CargoToml = Join-Path $RepoRoot "plugin\Cargo.toml"
if (-not (Test-Path $CargoToml)) {
    throw "plugin\Cargo.toml not found: $CargoToml"
}
if ([string]::IsNullOrWhiteSpace($Version)) {
    $tomlText = [System.IO.File]::ReadAllText($CargoToml, [System.Text.Encoding]::UTF8)
    $match = [regex]::Match($tomlText, '(?m)^\s*version\s*=\s*"([^"]+)"')
    if ($match.Success) {
        $Version = $match.Groups[1].Value
    } else {
        $Version = "0.1.1"
    }
}

$DllPath = Join-Path $RepoRoot "plugin\target\release\sammie_roto_2.dll"
$AexPath = Join-Path $RepoRoot "plugin\target\release\YZSammieRoto2.aex"

# Rebuild release binary with path remapping and stripped debug info so no
# local usernames or .pdb paths leak into the distributed .aex binary.
# Put $env:USERPROFILE first so more specific prefixes win (last match wins in rustc).
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$RustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE ".rustup" }
$RemapFlags = @(
    "--remap-path-prefix=$env:USERPROFILE=/user",
    "--remap-path-prefix=$CargoHome=/cargo",
    "--remap-path-prefix=$RustupHome=/rustup",
    "--remap-path-prefix=$RepoRoot=/src",
    "-C", "link-arg=/DEBUG:NONE"
)
$PrevEncodedRustFlags = $env:CARGO_ENCODED_RUSTFLAGS
$PrevRustFlags = $env:RUSTFLAGS
try {
    # CARGO_ENCODED_RUSTFLAGS splits on 0x1f so paths containing spaces remap cleanly.
    $env:RUSTFLAGS = $null
    $env:CARGO_ENCODED_RUSTFLAGS = ($RemapFlags -join ([char]0x1f))
    cargo build --manifest-path $CargoToml --release --lib
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release failed with exit code $LASTEXITCODE"
    }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $PrevEncodedRustFlags
    $env:RUSTFLAGS = $PrevRustFlags
}

if (-not (Test-Path $DllPath)) {
    throw "Expected built DLL not found: $DllPath"
}
Copy-Item -LiteralPath $DllPath -Destination $AexPath -Force

# Binary sanity & leak scan (both ASCII and UTF-16LE).
$Bytes = [System.IO.File]::ReadAllBytes($AexPath)
$Ascii = [System.Text.Encoding]::ASCII.GetString($Bytes)
$Utf16Even = [System.Text.Encoding]::Unicode.GetString($Bytes)
$Utf16Odd = if ($Bytes.Length -gt 2) { [System.Text.Encoding]::Unicode.GetString($Bytes, 1, $Bytes.Length - 1) } else { "" }

foreach ($required in @("YZ_SammieRoto2", "MIB8", "EffectMain")) {
    if (-not $Ascii.Contains($required)) {
        throw "Refusing to package: required marker '$required' missing inside $AexPath"
    }
}

$BinaryForbidden = @(".pdb", "sammie_roto_2.pdb", "SammieRoto2.pdb", "YZSammieRoto2.pdb")
if ($env:USERNAME -and $env:USERNAME.Length -ge 3 -and $env:USERNAME.ToLowerInvariant() -notin @("user", "runner", "admin", "root")) {
    $BinaryForbidden += $env:USERNAME
}
if ($env:USERPROFILE -and $env:USERPROFILE.Length -ge 4) {
    $BinaryForbidden += $env:USERPROFILE
}

foreach ($pat in $BinaryForbidden) {
    if ($Ascii.IndexOf($pat, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
        throw "Refusing to package: forbidden ASCII pattern '$pat' leaked inside $AexPath"
    }
    if (($Utf16Even.IndexOf($pat, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) -or
        ($Utf16Odd.IndexOf($pat, [System.StringComparison]::OrdinalIgnoreCase) -ge 0)) {
        throw "Refusing to package: forbidden UTF-16LE pattern '$pat' leaked inside $AexPath"
    }
}
Write-Host "Binary PiPL & leak scan passed (ASCII + UTF-16LE, 0 hits)."

$PkgName = "YZ-Sammie-Roto-2-v$Version-windows-x64"
$Stage = Join-Path $OutputDir $PkgName
$ZipPath = Join-Path $OutputDir "$PkgName.zip"
$ShaPath = "$ZipPath.sha256"

if (Test-Path $Stage) {
    Remove-Item -LiteralPath $Stage -Recurse -Force
}
if (Test-Path $ZipPath) {
    Remove-Item -LiteralPath $ZipPath -Force
}
if (Test-Path $ShaPath) {
    Remove-Item -LiteralPath $ShaPath -Force
}
New-Item -ItemType Directory -Force -Path $Stage | Out-Null

Copy-Item -LiteralPath $AexPath -Destination (Join-Path $Stage "YZSammieRoto2.aex") -Force
foreach ($doc in @("README.md", "LICENSE", "NOTICE.md", "THIRD_PARTY_NOTICES.md", "protocol.md")) {
    $src = Join-Path $RepoRoot $doc
    if (Test-Path $src) {
        Copy-Item -LiteralPath $src -Destination (Join-Path $Stage $doc) -Force
    }
}

$UsageGuideSrc = Join-Path $RepoRoot "docs\USAGE_GUIDE.md"
if (Test-Path $UsageGuideSrc) {
    $DocsDst = Join-Path $Stage "docs"
    New-Item -ItemType Directory -Force -Path $DocsDst | Out-Null
    Copy-Item -LiteralPath $UsageGuideSrc -Destination (Join-Path $DocsDst "USAGE_GUIDE.md") -Force
}

$DocsImagesSrc = Join-Path $RepoRoot "docs\images"
if (Test-Path $DocsImagesSrc) {
    $DocsImagesDst = Join-Path $Stage "docs\images"
    New-Item -ItemType Directory -Force -Path $DocsImagesDst | Out-Null
    Get-ChildItem -LiteralPath $DocsImagesSrc -File | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $DocsImagesDst $_.Name) -Force
    }
}

foreach ($bat in @("Install.bat", "Uninstall.bat")) {
    $batSrc = Join-Path $RepoRoot $bat
    if (-not (Test-Path -LiteralPath $batSrc)) {
        throw "Refusing to package: missing root launcher '$batSrc'"
    }
    $batBytes = [System.IO.File]::ReadAllBytes($batSrc)
    $batText = [System.Text.Encoding]::UTF8.GetString($batBytes)
    if ($batText -notmatch "chcp 65001") {
        throw "Refusing to package: '$bat' must contain 'chcp 65001'"
    }
    # Require CRLF line endings for Windows .bat files (no bare LF).
    if ($batText -match "(?<!\r)\n") {
        $batText = ($batText -replace "\r?\n", "`r`n")
        [System.IO.File]::WriteAllText((Join-Path $Stage $bat), $batText, (New-Object System.Text.UTF8Encoding($false)))
    } else {
        Copy-Item -LiteralPath $batSrc -Destination (Join-Path $Stage $bat) -Force
    }
}

$ScriptsDst = Join-Path $Stage "scripts"
New-Item -ItemType Directory -Force -Path $ScriptsDst | Out-Null
foreach ($psName in @("install.ps1", "uninstall.ps1")) {
    $psSrc = Join-Path $RepoRoot "scripts\$psName"
    if (-not (Test-Path -LiteralPath $psSrc)) {
        throw "Refusing to package: missing script '$psSrc'"
    }
    Copy-Item -LiteralPath $psSrc -Destination (Join-Path $ScriptsDst $psName) -Force
}

# Copy worker source without venvs, build/dist/runtime/models/sessions, caches, weights, or logs.
$SkipDirNames = @(".venv", "target", "dist", "build", "runtime", "models", "sessions", "__pycache__", ".pytest_cache")
$SkipExts = @(".pt", ".pth", ".safetensors", ".onnx", ".engine", ".pdb", ".pyc", ".log", ".part")
$SkipFileNames = @("daemon.json", "config.json", "daemon.lock", "license_consent.json")

$WorkerSrc = Join-Path $RepoRoot "worker"
if (Test-Path $WorkerSrc) {
    $WorkerDst = Join-Path $Stage "worker"
    New-Item -ItemType Directory -Force -Path $WorkerDst | Out-Null
    Get-ChildItem -LiteralPath $WorkerSrc -Recurse -File | ForEach-Object {
        $rel = $_.FullName.Substring($WorkerSrc.Length).TrimStart('\', '/')
        $parts = $rel -split '[\\/]'
        foreach ($part in $parts) {
            if ($SkipDirNames -contains $part) {
                return
            }
        }
        if ($SkipExts -contains $_.Extension.ToLowerInvariant()) {
            return
        }
        if ($SkipFileNames -contains $_.Name.ToLowerInvariant()) {
            return
        }
        $dstFile = Join-Path $WorkerDst $rel
        $dstDir = Split-Path -Parent $dstFile
        if (-not (Test-Path $dstDir)) {
            New-Item -ItemType Directory -Force -Path $dstDir | Out-Null
        }
        Copy-Item -LiteralPath $_.FullName -Destination $dstFile -Force
    }
}

# Stage hygiene & text leak scan.
$TextExts = @(".md", ".bat", ".command", ".ps1", ".sh", ".py", ".pyw", ".js", ".mjs", ".css", ".html", ".json", ".toml", ".txt", ".yml", ".yaml")
$TextForbidden = @()
if ($env:USERNAME -and $env:USERNAME.Length -ge 3 -and $env:USERNAME.ToLowerInvariant() -notin @("user", "runner", "admin", "root")) {
    $TextForbidden += $env:USERNAME
}
if ($env:USERPROFILE -and $env:USERPROFILE.Length -ge 4) {
    $TextForbidden += $env:USERPROFILE
}

Get-ChildItem -LiteralPath $Stage -Recurse -File | ForEach-Object {
    $rel = $_.FullName.Substring($Stage.Length).TrimStart('\', '/')
    if ($SkipExts -contains $_.Extension.ToLowerInvariant()) {
        throw "Refusing to package: forbidden file extension in staged artifact: $rel"
    }
    if ($TextExts -contains $_.Extension.ToLowerInvariant()) {
        $txt = [System.IO.File]::ReadAllText($_.FullName, [System.Text.Encoding]::UTF8)
        foreach ($pat in $TextForbidden) {
            if ($txt.IndexOf($pat, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw "Refusing to package: local path/username pattern '$pat' leaked in staged file: $rel"
            }
        }
    }
}
Write-Host "Stage hygiene & text leak scan passed (0 hits)."

Compress-Archive -LiteralPath $Stage -DestinationPath $ZipPath -Force
$Hash = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
$ShaLine = "$Hash  $(Split-Path -Leaf $ZipPath)`n"
[System.IO.File]::WriteAllText($ShaPath, $ShaLine, (New-Object System.Text.UTF8Encoding($false)))

Write-Host "Packaged release : $ZipPath"
Write-Host "SHA256 file      : $ShaPath"
Write-Host "SHA256           : $Hash"
Write-Host "Stage kept at    : $Stage"
