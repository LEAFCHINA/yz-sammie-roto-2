[CmdletBinding()]
param(
    [string]$AexPath = "",
    [string]$WorkerDir = "",
    [string]$PluginDir = "",
    [string]$DataDir = "",
    [string]$RuntimeDir = "",
    [string]$ModelsDir = "",
    [ValidateSet("auto", "cu130", "cu126", "cpu")]
    [string]$Backend = "auto",
    [switch]$SetupWorker,
    [switch]$Managed,
    [switch]$Yes
)

$ErrorActionPreference = "Stop"

$SammieVersion = "2.5.1"
$SammieZipUrl = "https://github.com/Zarxrax/Sammie-Roto-2/releases/download/v2.5.1/Sammie-Roto.zip"
$SammieZipSize = 7116934
$SammieZipSha256 = "c921688a755581b7b3b12bd27894f082ea344b2bd39f8002f03bd23bed207cbd"

function Resolve-Sr2BackendInfo {
    param([string]$Requested)
    $gpuName = ""
    $detected = "cpu"
    $nvidiaSmi = Get-Command nvidia-smi -ErrorAction SilentlyContinue
    if ($nvidiaSmi) {
        try {
            $rows = & $nvidiaSmi.Source --query-gpu=name,compute_cap --format=csv,noheader 2>$null
            if ($LASTEXITCODE -eq 0 -and $rows) {
                $first = @($rows)[0].ToString().Trim()
                $parts = $first -split ","
                if ($parts.Count -ge 2) {
                    $gpuName = ($parts[0..($parts.Count - 2)] -join ",").Trim()
                    $capStr = $parts[$parts.Count - 1].Trim()
                    $cap = 0.0
                    if ([double]::TryParse($capStr, [System.Globalization.NumberStyles]::Float, [System.Globalization.CultureInfo]::InvariantCulture, [ref]$cap)) {
                        if ($cap -ge 7.5) {
                            $detected = "cu130"
                        } elseif ($cap -ge 5.0) {
                            $detected = "cu126"
                        } else {
                            $detected = "cpu"
                        }
                    } else {
                        $detected = "cu130"
                    }
                } else {
                    $gpuName = $first
                    $detected = "cu130"
                }
            }
        } catch {
            $detected = "cpu"
        }
    }

    $chosen = if ($Requested -ne "auto") { $Requested } else { $detected }
    $sizeEst = switch ($chosen) {
        "cu130" { "~2.8 GB" }
        "cu126" { "~2.6 GB" }
        default { "~0.6 GB" }
    }
    return @{
        Backend = $chosen
        GpuName = if ($gpuName) { $gpuName } else { "None detected / 未检测到 NVIDIA GPU" }
        SizeEst = $sizeEst
    }
}

function Find-UvExecutable {
    $cmd = Get-Command uv -ErrorAction SilentlyContinue
    if ($cmd) {
        return $cmd.Source
    }
    $candidates = @()
    if ($env:USERPROFILE) {
        $candidates += (Join-Path $env:USERPROFILE ".local\bin\uv.exe")
        $candidates += (Join-Path $env:USERPROFILE ".cargo\bin\uv.exe")
    }
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate) {
            return $candidate
        }
    }
    return $null
}

function Install-UvExecutable {
    Write-Host "Installing uv via official installer (https://astral.sh/uv/install.ps1) ..."
    $prevExec = $null
    powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://astral.sh/uv/install.ps1 | iex"
    if ($LASTEXITCODE -ne 0) {
        throw "Official uv installation failed (exit code $LASTEXITCODE). Install manually from https://docs.astral.sh/uv/"
    }
    # Refresh PATH in current session so newly installed uv.exe is immediately discoverable.
    $extraDirs = @()
    if ($env:USERPROFILE) {
        $extraDirs += (Join-Path $env:USERPROFILE ".local\bin")
        $extraDirs += (Join-Path $env:USERPROFILE ".cargo\bin")
    }
    $currentParts = @($env:PATH -split ";")
    foreach ($d in $extraDirs) {
        if ((Test-Path -LiteralPath $d) -and ($currentParts -notcontains $d)) {
            $env:PATH = "$d;$env:PATH"
        }
    }
    $found = Find-UvExecutable
    if (-not $found) {
        throw "uv was installed but uv.exe could not be located. Please restart terminal or install from https://docs.astral.sh/uv/"
    }
    return $found
}

function Read-PromptLine {
    param([string]$Prompt)
    if ([Console]::IsInputRedirected) {
        Write-Host -NoNewline $Prompt
        return [Console]::In.ReadLine()
    }
    return Read-Host $Prompt
}

function Seed-DirectoryMissing {
    param(
        [string]$SourceDir,
        [string]$TargetDir
    )
    if (-not (Test-Path -LiteralPath $SourceDir)) {
        return
    }
    New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null
    Get-ChildItem -LiteralPath $SourceDir -Recurse -File | ForEach-Object {
        $rel = $_.FullName.Substring($SourceDir.Length).TrimStart('\', '/')
        $dstFile = Join-Path $TargetDir $rel
        if (-not (Test-Path -LiteralPath $dstFile)) {
            $dstParent = Split-Path -Parent $dstFile
            if (-not (Test-Path -LiteralPath $dstParent)) {
                New-Item -ItemType Directory -Force -Path $dstParent | Out-Null
            }
            Copy-Item -LiteralPath $_.FullName -Destination $dstFile
        }
    }
}

function Copy-ManagedWorker {
    param(
        [string]$SourceWorkerDir,
        [string]$DestWorkerDir
    )
    $srcResolved = (Resolve-Path -LiteralPath $SourceWorkerDir).Path.TrimEnd('\', '/')
    New-Item -ItemType Directory -Force -Path $DestWorkerDir | Out-Null
    $dstResolved = (Resolve-Path -LiteralPath $DestWorkerDir).Path.TrimEnd('\', '/')
    if ($srcResolved -ieq $dstResolved) {
        Write-Host "Managed worker directory already matches source: $dstResolved"
        return
    }

    # Copy/update worker source without deleting or overwriting any existing .venv/.
    $skipDirNames = @(".venv", "__pycache__", ".pytest_cache", "tests", "models", "runtime", "sessions", "dist", "build")
    $skipExts = @(".log", ".part", ".pt", ".pth", ".safetensors", ".onnx", ".pyc")
    $skipFileNames = @("daemon.json", "config.json", "daemon.lock", "license_consent.json")

    Get-ChildItem -LiteralPath $SourceWorkerDir -Recurse -File | ForEach-Object {
        $rel = $_.FullName.Substring($SourceWorkerDir.Length).TrimStart('\', '/')
        $parts = $rel -split '[\\/]'
        foreach ($part in $parts) {
            if ($skipDirNames -contains $part) {
                return
            }
        }
        if ($skipExts -contains $_.Extension.ToLowerInvariant()) {
            return
        }
        if ($skipFileNames -contains $_.Name.ToLowerInvariant()) {
            return
        }
        $dstFile = Join-Path $DestWorkerDir $rel
        $dstParent = Split-Path -Parent $dstFile
        if (-not (Test-Path -LiteralPath $dstParent)) {
            New-Item -ItemType Directory -Force -Path $dstParent | Out-Null
        }
        Copy-Item -LiteralPath $_.FullName -Destination $dstFile -Force
    }
    Write-Host "Copied managed worker/ (existing .venv preserved) : $dstResolved"
}

function Test-IsReparsePoint {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return $false
    }
    $item = Get-Item -LiteralPath $Path -Force
    return [bool]($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint)
}

function Ensure-CheckpointsJunction {
    param(
        [string]$EffectiveRuntimeDir,
        [string]$EffectiveModelsDir
    )
    $ckptPath = Join-Path $EffectiveRuntimeDir "checkpoints"
    $ckptDistPath = Join-Path $EffectiveRuntimeDir "checkpoints_dist"

    New-Item -ItemType Directory -Force -Path $EffectiveModelsDir | Out-Null

    if (Test-Path -LiteralPath $ckptPath) {
        if (Test-IsReparsePoint -Path $ckptPath) {
            $item = Get-Item -LiteralPath $ckptPath -Force
            $targetResolved = (Resolve-Path -LiteralPath $EffectiveModelsDir).Path.TrimEnd('\')
            $currentTarget = ""
            if ($item.Target) {
                $currentTarget = (@($item.Target)[0]).ToString().TrimEnd('\')
            }
            if ($currentTarget -and ($currentTarget -ieq $targetResolved)) {
                return
            }
            # Remove only the reparse link itself, never recurse into target weights.
            & cmd.exe /c "rmdir `"$ckptPath`"" | Out-Null
            if ($LASTEXITCODE -ne 0 -or (Test-IsReparsePoint -Path $ckptPath)) {
                throw "Failed to safely remove existing junction '$ckptPath'."
            }
        } else {
            if (-not (Test-Path -LiteralPath $ckptDistPath)) {
                Move-Item -LiteralPath $ckptPath -Destination $ckptDistPath
            } else {
                Seed-DirectoryMissing -SourceDir $ckptPath -TargetDir $EffectiveModelsDir
                $backupPath = Join-Path $EffectiveRuntimeDir ("checkpoints_old_" + [DateTimeOffset]::UtcNow.ToUnixTimeSeconds())
                Move-Item -LiteralPath $ckptPath -Destination $backupPath
                Write-Host "Moved existing checkpoints directory to: $backupPath"
            }
        }
    }

    Seed-DirectoryMissing -SourceDir $ckptDistPath -TargetDir $EffectiveModelsDir

    Write-Host "Linking checkpoints junction: $ckptPath -> $EffectiveModelsDir"
    & cmd.exe /c "mklink /J `"$ckptPath`" `"$EffectiveModelsDir`"" | Out-Host
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to create directory junction '$ckptPath' -> '$EffectiveModelsDir' (exit code $LASTEXITCODE)."
    }
}

function Read-ExistingConfig {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return $null
    }
    try {
        $raw = [System.IO.File]::ReadAllText($Path, [System.Text.Encoding]::UTF8)
        return ($raw | ConvertFrom-Json)
    } catch {
        Write-Warning "Existing config.json could not be parsed; a fresh config will be written: $Path"
        return $null
    }
}

function Test-HasPopulatedDataDir {
    param([string]$Dir)
    if ([string]::IsNullOrWhiteSpace($Dir) -or -not (Test-Path -LiteralPath $Dir)) {
        return $false
    }
    foreach ($marker in @("config.json", "models", "runtime")) {
        if (Test-Path -LiteralPath (Join-Path $Dir $marker)) {
            return $true
        }
    }
    return $false
}

function Resolve-Sr2DataDir {
    param([string]$ExplicitDataDir)
    if (-not [string]::IsNullOrWhiteSpace($ExplicitDataDir)) {
        return @{ Path = $ExplicitDataDir; ReusedLegacy = $false }
    }
    if (-not [string]::IsNullOrWhiteSpace($env:YZ_SR2_DATA_DIR)) {
        return @{ Path = $env:YZ_SR2_DATA_DIR; ReusedLegacy = $false }
    }
    $baeRoot = Join-Path $env:LOCALAPPDATA "BAE"
    $newDir = Join-Path $baeRoot "YZSammieRoto2"
    $legacyDir = Join-Path $baeRoot "SammieRoto2"
    if (Test-HasPopulatedDataDir -Dir $newDir) {
        return @{ Path = $newDir; ReusedLegacy = $false }
    }
    if (Test-HasPopulatedDataDir -Dir $legacyDir) {
        return @{ Path = $legacyDir; ReusedLegacy = $true }
    }
    return @{ Path = $newDir; ReusedLegacy = $false }
}

function Remove-LegacyPluginIfPresent {
    param([string]$PluginsRoot)
    $legacyDir = Join-Path $PluginsRoot "SammieRoto2"
    $legacyAex = Join-Path $legacyDir "SammieRoto2.aex"
    if (Test-Path -LiteralPath $legacyAex) {
        Write-Host "Removing legacy plug-in to avoid duplicate Match Name YZ_SammieRoto2: $legacyAex"
        try {
            Remove-Item -LiteralPath $legacyAex -Force -ErrorAction Stop
        } catch {
            $errMsg = $_.Exception.Message
            Write-Warning "Could not remove legacy $legacyAex ($errMsg)."
            Write-Warning "Aborted BEFORE copying YZSammieRoto2.aex so two copies of YZ_SammieRoto2 never coexist."
            Write-Warning "Please close BAE completely (wait a few seconds for bae-aex-runner exit) and re-run Install.bat / .\scripts\install.ps1."
            throw
        }
    }
    if (Test-Path -LiteralPath $legacyDir) {
        $remaining = @(Get-ChildItem -LiteralPath $legacyDir -Force -ErrorAction SilentlyContinue)
        if ($remaining.Count -eq 0) {
            Remove-Item -LiteralPath $legacyDir -Force -ErrorAction SilentlyContinue
        }
    }
}

function Try-RunBootstrapScript {
    param(
        [string]$UvPath,
        [string]$WorkerRoot,
        [string]$EffectiveRuntimeDir,
        [string]$EffectiveModelsDir,
        [string]$ResolvedBackend
    )
    $bootstrapPy = Join-Path $WorkerRoot "sr2_worker\bootstrap.py"
    if (-not (Test-Path -LiteralPath $bootstrapPy)) {
        return $false
    }
    $prevPythonPath = $env:PYTHONPATH
    $ranBootstrap = $false
    try {
        $env:PYTHONPATH = $WorkerRoot
        $helpOut = & $UvPath run --no-project --python 3.12 python -m sr2_worker.bootstrap --help 2>$null
        if ($LASTEXITCODE -ne 0 -or -not $helpOut) {
            return $false
        }
        $helpText = ($helpOut -join "`n")
        if (($helpText -notmatch "--runtime-dir") -or ($helpText -notmatch "--models-dir") -or ($helpText -notmatch "--backend")) {
            return $false
        }
        Write-Host "Running worker/sr2_worker/bootstrap.py ..."
        $ranBootstrap = $true
        $argsList = @(
            "run", "--no-project", "--python", "3.12",
            "python", "-m", "sr2_worker.bootstrap",
            "--runtime-dir", $EffectiveRuntimeDir,
            "--models-dir", $EffectiveModelsDir,
            "--backend", $ResolvedBackend
        )
        & $UvPath @argsList
        if ($LASTEXITCODE -ne 0) {
            throw "sr2_worker.bootstrap failed with exit code $LASTEXITCODE"
        }
        return $true
    } catch {
        if ($ranBootstrap) {
            throw
        }
        return $false
    } finally {
        $env:PYTHONPATH = $prevPythonPath
    }
}

function Setup-SammieRuntime {
    param(
        [string]$UvPath,
        [string]$EffectiveDataDir,
        [string]$EffectiveRuntimeDir,
        [string]$EffectiveModelsDir,
        [string]$ResolvedBackend,
        [string]$WorkerRoot
    )
    if (Try-RunBootstrapScript -UvPath $UvPath -WorkerRoot $WorkerRoot -EffectiveRuntimeDir $EffectiveRuntimeDir -EffectiveModelsDir $EffectiveModelsDir -ResolvedBackend $ResolvedBackend) {
        return
    }

    $pyproject = Join-Path $EffectiveRuntimeDir "pyproject.toml"
    if (-not (Test-Path -LiteralPath $pyproject)) {
        $tmpRoot = Join-Path $EffectiveDataDir ("tmp_bootstrap_" + [Guid]::NewGuid().ToString("N"))
        $zipFile = Join-Path $tmpRoot "Sammie-Roto.zip"
        $extractDir = Join-Path $tmpRoot "extract"
        New-Item -ItemType Directory -Force -Path $extractDir | Out-Null
        try {
            Write-Host "Downloading Sammie-Roto-2 v$SammieVersion ($SammieZipSize bytes) ..."
            Write-Host "URL: $SammieZipUrl"
            $prevProgress = $ProgressPreference
            $ProgressPreference = "SilentlyContinue"
            try {
                Invoke-WebRequest -Uri $SammieZipUrl -OutFile $zipFile -UseBasicParsing
            } finally {
                $ProgressPreference = $prevProgress
            }

            $actualSize = (Get-Item -LiteralPath $zipFile).Length
            if ($actualSize -ne $SammieZipSize) {
                throw "Archive size mismatch for Sammie-Roto.zip: expected $SammieZipSize bytes, got $actualSize bytes."
            }
            $actualHash = (Get-FileHash -LiteralPath $zipFile -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($actualHash -ne $SammieZipSha256) {
                throw "SHA-256 verification failed for Sammie-Roto.zip: expected $SammieZipSha256, got $actualHash."
            }
            Write-Host "Verified SHA-256: $actualHash"

            Expand-Archive -LiteralPath $zipFile -DestinationPath $extractDir -Force
            $srcRoot = Join-Path $extractDir "Sammie-Roto-2"
            if (-not (Test-Path -LiteralPath (Join-Path $srcRoot "pyproject.toml"))) {
                $found = Get-ChildItem -LiteralPath $extractDir -Recurse -Filter "pyproject.toml" | Select-Object -First 1
                if (-not $found) {
                    throw "Could not locate pyproject.toml inside extracted Sammie-Roto.zip."
                }
                $srcRoot = $found.Directory.FullName
            }

            $runtimeParent = Split-Path -Parent $EffectiveRuntimeDir
            if (-not (Test-Path -LiteralPath $runtimeParent)) {
                New-Item -ItemType Directory -Force -Path $runtimeParent | Out-Null
            }
            New-Item -ItemType Directory -Force -Path $EffectiveRuntimeDir | Out-Null

            Get-ChildItem -LiteralPath $srcRoot -Force | ForEach-Object {
                if ($_.Name -eq ".venv") {
                    return
                }
                $dst = Join-Path $EffectiveRuntimeDir $_.Name
                if (Test-Path -LiteralPath $dst) {
                    Remove-Item -LiteralPath $dst -Recurse -Force
                }
                Move-Item -LiteralPath $_.FullName -Destination $dst
            }
        } finally {
            if (Test-Path -LiteralPath $tmpRoot) {
                Remove-Item -LiteralPath $tmpRoot -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
    } else {
        Write-Host "Sammie-Roto-2 runtime already extracted (existing .venv preserved): $EffectiveRuntimeDir"
    }

    Ensure-CheckpointsJunction -EffectiveRuntimeDir $EffectiveRuntimeDir -EffectiveModelsDir $EffectiveModelsDir

    Write-Host "Creating/syncing isolated Python 3.12 uv venv (extra: $ResolvedBackend) in $EffectiveRuntimeDir ..."
    Push-Location $EffectiveRuntimeDir
    try {
        & $UvPath sync --frozen --python 3.12 --extra $ResolvedBackend
        if ($LASTEXITCODE -ne 0) {
            throw "uv sync --frozen --python 3.12 --extra $ResolvedBackend failed with exit code $LASTEXITCODE."
        }
    } finally {
        Pop-Location
    }
}

$RepoRoot = Split-Path -Parent $PSScriptRoot
$WorkerDirExplicit = -not [string]::IsNullOrWhiteSpace($WorkerDir)
$IsReleasePackage = -not (Test-Path -LiteralPath (Join-Path $RepoRoot "plugin\Cargo.toml"))
$UseManaged = [bool]$Managed -or ($IsReleasePackage -and -not $WorkerDirExplicit)

if ([string]::IsNullOrWhiteSpace($AexPath)) {
    $rootAex = Join-Path $RepoRoot "YZSammieRoto2.aex"
    $relAex = Join-Path $RepoRoot "plugin\target\release\YZSammieRoto2.aex"
    $relDll = Join-Path $RepoRoot "plugin\target\release\sammie_roto_2.dll"
    if (Test-Path -LiteralPath $rootAex) {
        $AexPath = $rootAex
    } elseif (Test-Path -LiteralPath $relAex) {
        $AexPath = $relAex
    } elseif (Test-Path -LiteralPath $relDll) {
        $AexPath = $relDll
    } else {
        throw "YZSammieRoto2.aex not found. Extract the release zip or build with: cargo build --manifest-path plugin\Cargo.toml --release"
    }
}
if (-not (Test-Path -LiteralPath $AexPath)) {
    throw "Plug-in binary not found: $AexPath"
}

if ([string]::IsNullOrWhiteSpace($WorkerDir)) {
    $WorkerDir = Join-Path $RepoRoot "worker"
}
if (-not (Test-Path -LiteralPath $WorkerDir)) {
    throw "Worker directory not found: $WorkerDir"
}
$SourceWorkerDir = (Resolve-Path -LiteralPath $WorkerDir).Path

$DataDirInfo = Resolve-Sr2DataDir -ExplicitDataDir $DataDir
$DataDir = $DataDirInfo.Path
$ExistingCfg = Read-ExistingConfig -Path (Join-Path $DataDir "config.json")

$EffectiveRuntimeDir = if (-not [string]::IsNullOrWhiteSpace($RuntimeDir)) {
    $RuntimeDir
} elseif ($ExistingCfg -and $ExistingCfg.runtime_dir) {
    $ExistingCfg.runtime_dir.ToString()
} else {
    Join-Path $DataDir "runtime\Sammie-Roto-2"
}
$EffectiveModelsDir = if (-not [string]::IsNullOrWhiteSpace($ModelsDir)) {
    $ModelsDir
} elseif ($ExistingCfg -and $ExistingCfg.models_dir) {
    $ExistingCfg.models_dir.ToString()
} else {
    Join-Path $DataDir "models"
}
$EffectiveSessionsDir = if ($ExistingCfg -and $ExistingCfg.sessions_dir) {
    $ExistingCfg.sessions_dir.ToString()
} else {
    Join-Path $DataDir "sessions"
}

$TargetWorkerDir = if ($UseManaged) { Join-Path $DataDir "worker" } else { $SourceWorkerDir }
$PluginsRoot = if (-not [string]::IsNullOrWhiteSpace($PluginDir)) { $PluginDir } else { Join-Path $env:LOCALAPPDATA "BAE\Plug-ins" }
$PluginDest = Join-Path $PluginsRoot "YZSammieRoto2"
$DestAex = Join-Path $PluginDest "YZSammieRoto2.aex"

$BackendInfo = Resolve-Sr2BackendInfo -Requested $Backend
$ResolvedBackend = $BackendInfo.Backend
$ExistingUv = Find-UvExecutable

# Show transparent bilingual summary & ask confirmation BEFORE any network download or file mutation.
if ($SetupWorker -and -not $Yes) {
    Write-Host "----------------------------------------------------------------------------"
    Write-Host " Installation Plan / 安装计划确认"
    Write-Host "----------------------------------------------------------------------------"
    Write-Host "  Plug-in path / 插件安装路径    : $DestAex"
    if ($UseManaged) {
        Write-Host "  Managed worker / 托管工作目录  : $TargetWorkerDir (safe to delete zip afterwards / 装完可删压缩包)"
    } else {
        Write-Host "  Worker dir / 工作目录          : $TargetWorkerDir (dev repo mode / 开发目录模式)"
    }
    Write-Host "  Runtime dir / 运行时目录       : $EffectiveRuntimeDir"
    Write-Host "  Models dir / 模型目录          : $EffectiveModelsDir"
    Write-Host "  Detected GPU / 检测到显卡      : $($BackendInfo.GpuName)"
    Write-Host "  PyTorch backend / 推理后端     : $ResolvedBackend (estimated download / 预计下载: $($BackendInfo.SizeEst))"
    if ($ResolvedBackend -eq "cpu") {
        Write-Host "  [WARNING] No CUDA GPU selected; CPU inference is much slower than GPU."
        Write-Host "  [提示] 当前将使用 CPU 推理，速度明显慢于 NVIDIA GPU。"
    }
    if ($ExistingUv) {
        Write-Host "  uv tool / 环境工具             : Found ($ExistingUv)"
    } else {
        Write-Host "  uv tool / 环境工具             : Missing -- will install via https://astral.sh/uv/install.ps1"
        Write-Host "                                   未检测到，将通过官方脚本自动安装 uv"
    }
    Write-Host "  Upstream runtime / 上游运行时  : Sammie-Roto-2 v$SammieVersion (~7.1 MB, SHA-256 verified)"
    Write-Host ""
    Write-Host "  Promise / 说明："
    Write-Host "   - NEVER modifies your system global Python / 绝不修改系统全局 Python。"
    Write-Host "   - Does NOT pre-download AI model weights / 不会预下载任何 AI 模型权重（按需在工作台内下载）。"
    if ($DataDirInfo.ReusedLegacy) {
        Write-Host "   - Reusing legacy data dir to preserve models/runtime / 自动沿用旧数据目录保留已有模型与环境。"
    }
    Write-Host "----------------------------------------------------------------------------"
    $reply = Read-PromptLine -Prompt "Proceed with installation? / 是否继续安装？ [Y/n]: "
    if ($reply -and $reply.Trim() -match '^(n|no)$') {
        Write-Host "Installation cancelled by user (zero downloads, no files changed) / 用户已取消安装（未执行任何下载或修改）。"
        exit 0
    }
    Write-Host ""
}

if ($DataDirInfo.ReusedLegacy) {
    Write-Host "Info: Reusing existing legacy data directory to preserve models/runtime: $DataDir"
}

# Remove legacy SammieRoto2\SammieRoto2.aex BEFORE copying the new binary so two
# copies of Match Name YZ_SammieRoto2 never coexist if BAE holds a lock.
Remove-LegacyPluginIfPresent -PluginsRoot $PluginsRoot

New-Item -ItemType Directory -Force -Path $PluginDest | Out-Null
New-Item -ItemType Directory -Force -Path $DataDir | Out-Null

$runningBae = Get-Process -Name "bae", "bae-aex-runner" -ErrorAction SilentlyContinue
if ($runningBae) {
    $names = ($runningBae | Select-Object -ExpandProperty ProcessName -Unique) -join ", "
    Write-Warning "Detected running BAE process(es): $names. If copy fails due to a file lock, close BAE completely and re-run Install.bat / scripts\install.ps1."
}

try {
    Copy-Item -LiteralPath $AexPath -Destination $DestAex -Force
} catch {
    $errMsg = $_.Exception.Message
    Write-Warning "Could not overwrite $DestAex ($errMsg)."
    Write-Warning "BAE or bae-aex-runner likely has YZSammieRoto2.aex locked. Please close BAE completely (wait a few seconds for runner exit) and re-run Install.bat / .\scripts\install.ps1."
    throw
}

if ($UseManaged) {
    Copy-ManagedWorker -SourceWorkerDir $SourceWorkerDir -DestWorkerDir $TargetWorkerDir
}

$ConfigPath = Join-Path $DataDir "config.json"
$AcceptedLicenses = [ordered]@{
    "s-lab-1.0"           = $false
    "cc-by-nc-4.0"        = $false
    "stability-community" = $false
}
if ($ExistingCfg -and $ExistingCfg.accepted_nc_licenses) {
    foreach ($key in @("s-lab-1.0", "cc-by-nc-4.0", "stability-community")) {
        $prop = $ExistingCfg.accepted_nc_licenses.PSObject.Properties[$key]
        if ($prop -and ($prop.Value -is [bool])) {
            $AcceptedLicenses[$key] = $prop.Value
        }
    }
}

$Config = [ordered]@{
    version              = 1
    worker_dir           = (Resolve-Path -LiteralPath $TargetWorkerDir).Path
    runtime_dir          = $EffectiveRuntimeDir
    models_dir           = $EffectiveModelsDir
    sessions_dir         = $EffectiveSessionsDir
    backend              = $ResolvedBackend
    accepted_nc_licenses = $AcceptedLicenses
}

New-Item -ItemType Directory -Force -Path $EffectiveModelsDir | Out-Null
New-Item -ItemType Directory -Force -Path $EffectiveSessionsDir | Out-Null

$Json = $Config | ConvertTo-Json -Depth 5
[System.IO.File]::WriteAllText($ConfigPath, $Json + "`n", (New-Object System.Text.UTF8Encoding($false)))

if ($SetupWorker) {
    $UvPath = $ExistingUv
    if (-not $UvPath) {
        $UvPath = Install-UvExecutable
    }
    Setup-SammieRuntime `
        -UvPath $UvPath `
        -EffectiveDataDir $DataDir `
        -EffectiveRuntimeDir $EffectiveRuntimeDir `
        -EffectiveModelsDir $EffectiveModelsDir `
        -ResolvedBackend $ResolvedBackend `
        -WorkerRoot $Config.worker_dir
}

$VenvPython = Join-Path $EffectiveRuntimeDir ".venv\Scripts\pythonw.exe"
Write-Host ""
Write-Host "Installed YZ Sammie roto 2 : $DestAex"
Write-Host "Wrote config               : $ConfigPath"
Write-Host "Worker directory           : $($Config.worker_dir)"
Write-Host "Runtime directory          : $EffectiveRuntimeDir"
Write-Host "Models directory           : $EffectiveModelsDir"
Write-Host "Selected backend           : $ResolvedBackend"
if ($UseManaged) {
    Write-Host ""
    Write-Host "============================================================================"
    Write-Host " 现在可以安全删除下载的压缩包和解压文件夹"
    Write-Host " You can now safely delete the downloaded ZIP and extracted folder."
    Write-Host "============================================================================"
}
if (-not (Test-Path -LiteralPath $VenvPython)) {
    Write-Host ""
    Write-Host "Next step -- set up the pinned Sammie-Roto-2 v$SammieVersion Python 3.12 runtime:"
    Write-Host "  Double-click Install.bat  OR run: .\scripts\install.ps1 -SetupWorker -Backend $ResolvedBackend"
}
Write-Host ""
Write-Host "Restart BAE or click 'Search Again' in Preferences > Plug-in & Script Folders."
Write-Host "Find the effect under: Effect > YZ Tools > YZ Sammie roto 2"
