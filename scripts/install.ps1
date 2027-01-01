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
    [switch]$SetupWorker
)

$ErrorActionPreference = "Stop"

$SammieVersion = "2.5.1"
$SammieZipUrl = "https://github.com/Zarxrax/Sammie-Roto-2/releases/download/v2.5.1/Sammie-Roto.zip"
$SammieZipSize = 7116934
$SammieZipSha256 = "c921688a755581b7b3b12bd27894f082ea344b2bd39f8002f03bd23bed207cbd"

function Resolve-Sr2Backend {
    param([string]$Requested)
    if ($Requested -ne "auto") {
        return $Requested
    }
    $nvidiaSmi = Get-Command nvidia-smi -ErrorAction SilentlyContinue
    if (-not $nvidiaSmi) {
        return "cpu"
    }
    try {
        $rows = & $nvidiaSmi.Source --query-gpu=name,compute_cap --format=csv,noheader 2>$null
        if ($LASTEXITCODE -ne 0 -or -not $rows) {
            return "cpu"
        }
        $first = @($rows)[0].ToString().Trim()
        $parts = $first -split ","
        if ($parts.Count -ge 2) {
            $capStr = $parts[$parts.Count - 1].Trim()
            $cap = 0.0
            if ([double]::TryParse($capStr, [System.Globalization.NumberStyles]::Float, [System.Globalization.CultureInfo]::InvariantCulture, [ref]$cap)) {
                if ($cap -ge 7.5) {
                    return "cu130"
                }
                return "cu126"
            }
        }
        return "cu130"
    } catch {
        return "cpu"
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
        if (Test-Path $candidate) {
            return $candidate
        }
    }
    return $null
}

function Seed-DirectoryMissing {
    param(
        [string]$SourceDir,
        [string]$TargetDir
    )
    if (-not (Test-Path $SourceDir)) {
        return
    }
    New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null
    Get-ChildItem -Path $SourceDir -Recurse -File | ForEach-Object {
        $rel = $_.FullName.Substring($SourceDir.Length).TrimStart('\', '/')
        $dstFile = Join-Path $TargetDir $rel
        if (-not (Test-Path $dstFile)) {
            $dstParent = Split-Path -Parent $dstFile
            if (-not (Test-Path $dstParent)) {
                New-Item -ItemType Directory -Force -Path $dstParent | Out-Null
            }
            Copy-Item -Path $_.FullName -Destination $dstFile
        }
    }
}

function Test-IsReparsePoint {
    param([string]$Path)
    if (-not (Test-Path $Path)) {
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

    if (Test-Path $ckptPath) {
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
            [System.IO.Directory]::Delete($ckptPath, $false)
        } else {
            if (-not (Test-Path $ckptDistPath)) {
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
    if (-not (Test-Path $Path)) {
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

function Try-RunBootstrapScript {
    param(
        [string]$UvPath,
        [string]$WorkerRoot,
        [string]$EffectiveRuntimeDir,
        [string]$EffectiveModelsDir,
        [string]$ResolvedBackend
    )
    $bootstrapPy = Join-Path $WorkerRoot "sr2_worker\bootstrap.py"
    if (-not (Test-Path $bootstrapPy)) {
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
    if (-not (Test-Path $pyproject)) {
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
            if (-not (Test-Path (Join-Path $srcRoot "pyproject.toml"))) {
                $found = Get-ChildItem -Path $extractDir -Recurse -Filter "pyproject.toml" | Select-Object -First 1
                if (-not $found) {
                    throw "Could not locate pyproject.toml inside extracted Sammie-Roto.zip."
                }
                $srcRoot = $found.Directory.FullName
            }

            $runtimeParent = Split-Path -Parent $EffectiveRuntimeDir
            if (-not (Test-Path $runtimeParent)) {
                New-Item -ItemType Directory -Force -Path $runtimeParent | Out-Null
            }
            New-Item -ItemType Directory -Force -Path $EffectiveRuntimeDir | Out-Null

            Get-ChildItem -LiteralPath $srcRoot -Force | ForEach-Object {
                $dst = Join-Path $EffectiveRuntimeDir $_.Name
                if (Test-Path $dst) {
                    Remove-Item -LiteralPath $dst -Recurse -Force
                }
                Move-Item -LiteralPath $_.FullName -Destination $dst
            }
        } finally {
            if (Test-Path $tmpRoot) {
                Remove-Item -LiteralPath $tmpRoot -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
    } else {
        Write-Host "Sammie-Roto-2 runtime already extracted: $EffectiveRuntimeDir"
    }

    Ensure-CheckpointsJunction -EffectiveRuntimeDir $EffectiveRuntimeDir -EffectiveModelsDir $EffectiveModelsDir

    Write-Host "Creating/syncing Python 3.12 uv venv (extra: $ResolvedBackend) in $EffectiveRuntimeDir ..."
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
            Write-Warning "Please close BAE completely (wait a few seconds for bae-aex-runner exit) and re-run .\scripts\install.ps1."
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

$RepoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($AexPath)) {
    $rootAex = Join-Path $RepoRoot "YZSammieRoto2.aex"
    $relAex = Join-Path $RepoRoot "plugin\target\release\YZSammieRoto2.aex"
    $relDll = Join-Path $RepoRoot "plugin\target\release\sammie_roto_2.dll"
    if (Test-Path $rootAex) {
        $AexPath = $rootAex
    } elseif (Test-Path $relAex) {
        $AexPath = $relAex
    } elseif (Test-Path $relDll) {
        $AexPath = $relDll
    } else {
        throw "YZSammieRoto2.aex not found. Extract the release zip or build with: cargo build --manifest-path plugin\Cargo.toml --release"
    }
}
if (-not (Test-Path $AexPath)) {
    throw "Plug-in binary not found: $AexPath"
}

if ([string]::IsNullOrWhiteSpace($WorkerDir)) {
    $WorkerDir = Join-Path $RepoRoot "worker"
}
if (-not (Test-Path $WorkerDir)) {
    throw "Worker directory not found: $WorkerDir"
}
$ResolvedWorkerDir = (Resolve-Path -LiteralPath $WorkerDir).Path

$DataDirInfo = Resolve-Sr2DataDir -ExplicitDataDir $DataDir
$DataDir = $DataDirInfo.Path
if ($DataDirInfo.ReusedLegacy) {
    Write-Host "Info: Reusing existing legacy data directory to preserve models/runtime: $DataDir"
}
$EffectiveRuntimeDir = if (-not [string]::IsNullOrWhiteSpace($RuntimeDir)) { $RuntimeDir } else { Join-Path $DataDir "runtime\Sammie-Roto-2" }
$EffectiveModelsDir = if (-not [string]::IsNullOrWhiteSpace($ModelsDir)) { $ModelsDir } else { Join-Path $DataDir "models" }
$EffectiveSessionsDir = Join-Path $DataDir "sessions"

$PluginsRoot = if (-not [string]::IsNullOrWhiteSpace($PluginDir)) { $PluginDir } else { Join-Path $env:LOCALAPPDATA "BAE\Plug-ins" }
$PluginDest = Join-Path $PluginsRoot "YZSammieRoto2"
$DestAex = Join-Path $PluginDest "YZSammieRoto2.aex"

# Remove legacy SammieRoto2\SammieRoto2.aex BEFORE copying the new binary so two
# copies of Match Name YZ_SammieRoto2 never coexist if BAE holds a lock.
Remove-LegacyPluginIfPresent -PluginsRoot $PluginsRoot

New-Item -ItemType Directory -Force -Path $PluginDest | Out-Null
New-Item -ItemType Directory -Force -Path $DataDir | Out-Null

$runningBae = Get-Process -Name "bae", "bae-aex-runner" -ErrorAction SilentlyContinue
if ($runningBae) {
    $names = ($runningBae | Select-Object -ExpandProperty ProcessName -Unique) -join ", "
    Write-Warning "Detected running BAE process(es): $names. If copy fails due to a file lock, close BAE completely and re-run scripts\install.ps1."
}

try {
    Copy-Item -LiteralPath $AexPath -Destination $DestAex -Force
} catch {
    $errMsg = $_.Exception.Message
    Write-Warning "Could not overwrite $DestAex ($errMsg)."
    Write-Warning "BAE or bae-aex-runner likely has YZSammieRoto2.aex locked. Please close BAE completely (wait a few seconds for runner exit) and re-run .\scripts\install.ps1."
    throw
}

$ResolvedBackend = Resolve-Sr2Backend -Requested $Backend
$ConfigPath = Join-Path $DataDir "config.json"
$ExistingCfg = Read-ExistingConfig -Path $ConfigPath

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
    worker_dir           = $ResolvedWorkerDir
    runtime_dir          = $EffectiveRuntimeDir
    models_dir           = $EffectiveModelsDir
    sessions_dir         = $EffectiveSessionsDir
    backend              = $ResolvedBackend
    accepted_nc_licenses = $AcceptedLicenses
}
if ([string]::IsNullOrWhiteSpace($ModelsDir) -and $ExistingCfg -and $ExistingCfg.models_dir) {
    $Config["models_dir"] = $ExistingCfg.models_dir.ToString()
    $EffectiveModelsDir = $Config["models_dir"]
}
if ([string]::IsNullOrWhiteSpace($RuntimeDir) -and $ExistingCfg -and $ExistingCfg.runtime_dir) {
    $Config["runtime_dir"] = $ExistingCfg.runtime_dir.ToString()
    $EffectiveRuntimeDir = $Config["runtime_dir"]
}
if ($ExistingCfg -and $ExistingCfg.sessions_dir) {
    $Config["sessions_dir"] = $ExistingCfg.sessions_dir.ToString()
    $EffectiveSessionsDir = $Config["sessions_dir"]
}

New-Item -ItemType Directory -Force -Path $EffectiveModelsDir | Out-Null
New-Item -ItemType Directory -Force -Path $EffectiveSessionsDir | Out-Null

$Json = $Config | ConvertTo-Json -Depth 5
[System.IO.File]::WriteAllText($ConfigPath, $Json + "`n", (New-Object System.Text.UTF8Encoding($false)))

if ($SetupWorker) {
    $UvPath = Find-UvExecutable
    if (-not $UvPath) {
        throw "uv is required for -SetupWorker. Install uv from https://docs.astral.sh/uv/ and re-run."
    }
    Setup-SammieRuntime `
        -UvPath $UvPath `
        -EffectiveDataDir $DataDir `
        -EffectiveRuntimeDir $EffectiveRuntimeDir `
        -EffectiveModelsDir $EffectiveModelsDir `
        -ResolvedBackend $ResolvedBackend `
        -WorkerRoot $ResolvedWorkerDir
}

$VenvPython = Join-Path $EffectiveRuntimeDir ".venv\Scripts\pythonw.exe"
Write-Host ""
Write-Host "Installed YZ Sammie roto 2 : $DestAex"
Write-Host "Wrote config               : $ConfigPath"
Write-Host "Worker directory           : $ResolvedWorkerDir"
Write-Host "Runtime directory          : $EffectiveRuntimeDir"
Write-Host "Models directory           : $EffectiveModelsDir"
Write-Host "Selected backend           : $ResolvedBackend"
if (-not (Test-Path $VenvPython)) {
    Write-Host ""
    Write-Host "Next step -- set up the pinned Sammie-Roto-2 v$SammieVersion Python 3.12 runtime:"
    Write-Host "  .\scripts\install.ps1 -SetupWorker -Backend $ResolvedBackend"
}
Write-Host ""
Write-Host "Restart BAE or click 'Search Again' in Preferences > Plug-in & Script Folders."
Write-Host "Find the effect under: Effect > YZ Tools > YZ Sammie roto 2"
