<#
.SYNOPSIS
    Standard per-user Windows uninstaller for MusicTag.
.DESCRIPTION
    Removes the MusicTag binaries, Start Menu shortcut, User PATH entry, and Windows
    Installed Apps registry entry. Preserves user settings and cache unless -Purge is passed.
#>
[CmdletBinding()]
param(
    [switch]$Purge
)

$ErrorActionPreference = 'Stop'

$InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\MusicTag'
$ShortcutPath = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\MusicTag.lnk'
$UninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MusicTag'

# Remove Start Menu shortcut.
if (Test-Path $ShortcutPath) {
    Remove-Item -Force $ShortcutPath
}

# Cleanly remove InstallDir from User PATH without disturbing any other PATH entries.
$UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (-not [string]::IsNullOrWhiteSpace($UserPath)) {
    $NormalizedTarget = $InstallDir.TrimEnd('\').ToLowerInvariant()
    $Filtered = ($UserPath -split ';') | Where-Object {
        -not [string]::IsNullOrWhiteSpace($_) -and
        $_.TrimEnd('\').ToLowerInvariant() -ne $NormalizedTarget
    }
    [Environment]::SetEnvironmentVariable('Path', ($Filtered -join ';'), 'User')
}

# Remove Windows Settings -> Apps uninstall registration.
if (Test-Path $UninstallKey) {
    Remove-Item -Path $UninstallKey -Force
}

# Remove ONLY MusicTag-owned files inside %LOCALAPPDATA%\Programs\MusicTag.
if (Test-Path $InstallDir) {
    foreach ($file in @('musictag-gui.exe', 'musictag.exe', 'README.md', 'LICENSE')) {
        $p = Join-Path $InstallDir $file
        if (Test-Path $p) {
            Remove-Item -Force $p
        }
    }
    # Remove uninstall.ps1 and empty MusicTag folder cleanly.
    $SelfScript = Join-Path $InstallDir 'uninstall.ps1'
    if (Test-Path $SelfScript) {
        Remove-Item -Force $SelfScript -ErrorAction SilentlyContinue
    }
    if ((Get-ChildItem -Path $InstallDir -Force | Measure-Object).Count -eq 0) {
        Remove-Item -Path $InstallDir -Force -ErrorAction SilentlyContinue
    }
}

if ($Purge) {
    $ConfigDir = Join-Path $env:APPDATA 'MusicTag\MusicTag\config'
    $CacheDir = Join-Path $env:LOCALAPPDATA 'MusicTag\MusicTag\cache'
    foreach ($p in @(
        (Join-Path $ConfigDir 'config.toml'),
        (Join-Path $CacheDir 'library_cache.db'),
        (Join-Path $CacheDir 'library_cache.db-wal'),
        (Join-Path $CacheDir 'library_cache.db-shm')
    )) {
        if (Test-Path $p) {
            Remove-Item -Force $p
        }
    }
    Write-Host 'Removed MusicTag configuration and local scan cache.'
} else {
    Write-Host 'Kept user settings and cache (pass -Purge to remove them).'
}

Write-Host 'MusicTag uninstalled cleanly.' -ForegroundColor Green
