[CmdletBinding()]
param(
    [switch]$RemoveModels,
    [switch]$Yes,
    [string]$PluginDir = "",
    [string]$DataDir = ""
)

$ErrorActionPreference = "Stop"

function Test-HasPopulatedDataDir {
    param([string]$Dir)
    if ([string]::IsNullOrWhiteSpace($Dir) -or -not (Test-Path -LiteralPath $Dir)) {
        return $false
    }
    foreach ($marker in @("config.json", "models", "runtime", "worker")) {
        if (Test-Path -LiteralPath (Join-Path $Dir $marker)) {
            return $true
        }
    }
    return $false
}

function Resolve-Sr2DataDir {
    param([string]$ExplicitDataDir)
    if (-not [string]::IsNullOrWhiteSpace($ExplicitDataDir)) {
        return $ExplicitDataDir
    }
    if (-not [string]::IsNullOrWhiteSpace($env:YZ_SR2_DATA_DIR)) {
        return $env:YZ_SR2_DATA_DIR
    }
    $baeRoot = Join-Path $env:LOCALAPPDATA "BAE"
    $newDir = Join-Path $baeRoot "YZSammieRoto2"
    $legacyDir = Join-Path $baeRoot "SammieRoto2"
    if (Test-HasPopulatedDataDir -Dir $newDir) {
        return $newDir
    }
    if (Test-HasPopulatedDataDir -Dir $legacyDir) {
        return $legacyDir
    }
    return $newDir
}

function Test-IsReparsePoint {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return $false
    }
    $item = Get-Item -LiteralPath $Path -Force
    return [bool]($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint)
}

function Read-PromptLine {
    param([string]$Prompt)
    if ([Console]::IsInputRedirected) {
        Write-Host -NoNewline $Prompt
        return [Console]::In.ReadLine()
    }
    return Read-Host $Prompt
}

function Stop-RunningSr2Daemon {
    param([string]$EffectiveDataDir)
    $daemonJson = Join-Path $EffectiveDataDir "daemon.json"
    if (-not (Test-Path -LiteralPath $daemonJson)) {
        return
    }
    try {
        $raw = [System.IO.File]::ReadAllText($daemonJson, [System.Text.Encoding]::UTF8)
        $info = $raw | ConvertFrom-Json
    } catch {
        Write-Warning "Could not parse $daemonJson; skipping graceful daemon shutdown."
        return
    }
    $daemonPort = $info.port
    $daemonToken = $info.token
    $daemonPid = $info.pid
    $daemonHost = if ($info.host) { $info.host.ToString() } else { "127.0.0.1" }
    if ($daemonHost -ne "127.0.0.1" -and $daemonHost -ne "localhost") {
        Write-Warning "Skipping shutdown for unexpected daemon host '$daemonHost'."
        return
    }
    if ($daemonPort -and $daemonToken) {
        $uri = "http://127.0.0.1:$daemonPort/shutdown"
        Write-Host "Stopping YZ Sammie roto 2 daemon (port $daemonPort, pid $daemonPid) / 正在优雅停止守护进程..."
        try {
            $headers = @{ "X-YZSR-Token" = $daemonToken.ToString() }
            Invoke-WebRequest -Uri $uri -Method Post -Headers $headers -Body "{}" -ContentType "application/json" -TimeoutSec 3 -UseBasicParsing | Out-Null
        } catch {
            # Daemon may already be exiting or stale.
        }
        if ($daemonPid) {
            $deadline = [DateTime]::UtcNow.AddSeconds(5)
            while ([DateTime]::UtcNow -lt $deadline) {
                $proc = Get-Process -Id ([int]$daemonPid) -ErrorAction SilentlyContinue
                if (-not $proc) {
                    break
                }
                Start-Sleep -Milliseconds 150
            }
        }
    }
}

function Unlink-CheckpointsReparseSafe {
    param([string]$RuntimeRoot)
    if (-not (Test-Path -LiteralPath $RuntimeRoot)) {
        return
    }
    $candidates = @(
        (Join-Path $RuntimeRoot "Sammie-Roto-2\checkpoints"),
        (Join-Path $RuntimeRoot "checkpoints")
    )
    foreach ($ckpt in $candidates) {
        if (Test-IsReparsePoint -Path $ckpt) {
            Write-Host "Unlinking junction safely (preserving models/): $ckpt"
            & cmd.exe /c "rmdir `"$ckpt`"" | Out-Null
            if ($LASTEXITCODE -ne 0 -or (Test-IsReparsePoint -Path $ckpt) -or (Test-Path -LiteralPath $ckpt)) {
                throw "ABORTED: Failed to safely unlink junction '$ckpt'. Refusing to recursively delete runtime directory to protect models/."
            }
        }
    }
    # Safety scan for any unexpected reparse point inside runtime/ before recursive delete.
    $extraLinks = @(Get-ChildItem -LiteralPath $RuntimeRoot -Recurse -Force -ErrorAction SilentlyContinue | Where-Object {
        $_.Attributes -band [System.IO.FileAttributes]::ReparsePoint
    })
    foreach ($link in $extraLinks) {
        if ($link.PSIsContainer) {
            & cmd.exe /c "rmdir `"$($link.FullName)`"" | Out-Null
        } else {
            [System.IO.File]::Delete($link.FullName)
        }
        if (Test-IsReparsePoint -Path $link.FullName) {
            throw "ABORTED: Could not unlink reparse point '$($link.FullName)' before deleting runtime/."
        }
    }
}

function Remove-PluginFolderSafe {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return
    }
    try {
        Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction Stop
        Write-Host "Removed plug-in folder / 已移除插件目录: $Path"
    } catch {
        Write-Warning "Could not remove $Path ($($_.Exception.Message))."
        Write-Warning "BAE or bae-aex-runner likely holds the plug-in locked. Please close BAE completely and re-run Uninstall.bat / 请先退出 BAE 后重新运行卸载程序。"
        throw
    }
}

function Get-DirectorySizeGB {
    param([string]$Dir)
    if (-not (Test-Path -LiteralPath $Dir)) {
        return "0.00 GB"
    }
    $sum = 0L
    Get-ChildItem -LiteralPath $Dir -Recurse -File -Force -ErrorAction SilentlyContinue | ForEach-Object {
        $sum += $_.Length
    }
    $gb = $sum / 1GB
    if ($gb -ge 1.0) {
        return ("{0:N2} GB" -f $gb)
    }
    return ("{0:N1} MB" -f ($sum / 1MB))
}

$EffectiveDataDir = Resolve-Sr2DataDir -ExplicitDataDir $DataDir
$PluginsRoot = if (-not [string]::IsNullOrWhiteSpace($PluginDir)) { $PluginDir } else { Join-Path $env:LOCALAPPDATA "BAE\Plug-ins" }

$TargetPluginDir = Join-Path $PluginsRoot "YZSammieRoto2"
$LegacyPluginDir = Join-Path $PluginsRoot "SammieRoto2"
$WorkerDir = Join-Path $EffectiveDataDir "worker"
$RuntimeDir = Join-Path $EffectiveDataDir "runtime"
$FramesCacheDir = Join-Path $EffectiveDataDir "frames_cache"
$ModelsDir = Join-Path $EffectiveDataDir "models"

Write-Host "Target plug-in dir / 插件目录 : $TargetPluginDir"
Write-Host "Target data dir / 数据目录    : $EffectiveDataDir"
Write-Host ""

# Gracefully stop ONLY YZ Sammie roto 2 daemon (never kill BAE).
Stop-RunningSr2Daemon -EffectiveDataDir $EffectiveDataDir

# Unlink checkpoints junction BEFORE removing runtime/ so models/ is NEVER traversed or wiped.
Unlink-CheckpointsReparseSafe -RuntimeRoot $RuntimeDir

# Remove plug-in binaries (current + legacy folder if present).
Remove-PluginFolderSafe -Path $TargetPluginDir
Remove-PluginFolderSafe -Path $LegacyPluginDir

# Remove managed worker/, runtime/, frames_cache/, and config/state/log files.
foreach ($dir in @($WorkerDir, $RuntimeDir, $FramesCacheDir)) {
    if (Test-Path -LiteralPath $dir) {
        Remove-Item -LiteralPath $dir -Recurse -Force
        Write-Host "Removed / 已删除: $dir"
    }
}
foreach ($fileName in @("config.json", "daemon.json", "daemon.lock", "plugin.log", "daemon.log")) {
    $filePath = Join-Path $EffectiveDataDir $fileName
    if (Test-Path -LiteralPath $filePath) {
        Remove-Item -LiteralPath $filePath -Force
        Write-Host "Removed / 已删除: $filePath"
    }
}

# Preserve models/ by default unless -RemoveModels is specified or user explicitly confirms [y/N].
if (Test-Path -LiteralPath $ModelsDir) {
    $modelsSize = Get-DirectorySizeGB -Dir $ModelsDir
    $deleteModels = [bool]$RemoveModels
    if (-not $deleteModels -and -not $Yes) {
        Write-Host ""
        Write-Host "Downloaded AI models folder / 已下载的 AI 模型目录: $ModelsDir ($modelsSize)"
        $reply = Read-PromptLine -Prompt "Also delete downloaded AI models? / 是否同时删除已下载的模型权重？ [y/N]: "
        if ($reply -and $reply.Trim() -match '^(y|yes)$') {
            $deleteModels = $true
        }
    }
    if ($deleteModels) {
        Remove-Item -LiteralPath $ModelsDir -Recurse -Force
        Write-Host "Removed models / 已删除模型目录: $ModelsDir"
    } else {
        Write-Host "Preserved models / 已保留模型目录（重新安装免重下）: $ModelsDir ($modelsSize)"
    }
}

# Remove data root only when completely empty.
if (Test-Path -LiteralPath $EffectiveDataDir) {
    $leftover = @(Get-ChildItem -LiteralPath $EffectiveDataDir -Force -ErrorAction SilentlyContinue)
    if ($leftover.Count -eq 0) {
        Remove-Item -LiteralPath $EffectiveDataDir -Force
        Write-Host "Removed empty data dir / 已删除空数据目录: $EffectiveDataDir"
    }
}

Write-Host ""
Write-Host "Uninstall complete / 卸载完成。"
