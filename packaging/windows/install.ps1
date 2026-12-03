<#
.SYNOPSIS
    Standard per-user Windows installer for MusicTag (no Administrator privileges required).
.DESCRIPTION
    Installs MusicTag into %LOCALAPPDATA%\Programs\MusicTag, creates a Start Menu shortcut,
    safely adds the install folder to the User PATH (never modifies System PATH), and
    registers MusicTag in Windows Settings -> Apps -> Installed Apps for clean uninstallation.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$GuiSrc = Join-Path $ScriptDir 'musictag-gui.exe'
$CliSrc = Join-Path $ScriptDir 'musictag.exe'

if (-not (Test-Path $GuiSrc) -or -not (Test-Path $CliSrc)) {
    throw 'musictag-gui.exe and musictag.exe must be in the same folder as install.ps1.'
}

$InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\MusicTag'
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

# Copy binaries, documentation, and the uninstaller into the install directory.
Copy-Item -Force $GuiSrc (Join-Path $InstallDir 'musictag-gui.exe')
Copy-Item -Force $CliSrc (Join-Path $InstallDir 'musictag.exe')

foreach ($extra in @('uninstall.ps1', 'README.md', 'LICENSE')) {
    $src = Join-Path $ScriptDir $extra
    if (Test-Path $src) {
        Copy-Item -Force $src (Join-Path $InstallDir $extra)
    }
}

# Create a Start Menu shortcut for the desktop GUI.
$StartMenuDir = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
New-Item -ItemType Directory -Force -Path $StartMenuDir | Out-Null
$ShortcutPath = Join-Path $StartMenuDir 'MusicTag.lnk'
$WshShell = New-Object -ComObject WScript.Shell
$Shortcut = $WshShell.CreateShortcut($ShortcutPath)
$Shortcut.TargetPath = Join-Path $InstallDir 'musictag-gui.exe'
$Shortcut.WorkingDirectory = $InstallDir
$Shortcut.Description = 'Modern native audio metadata editor built in Rust'
$Shortcut.Save()

# Safely append InstallDir to the User PATH (never touches System PATH; avoids duplicates).
$UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$Entries = @()
if (-not [string]::IsNullOrWhiteSpace($UserPath)) {
    $Entries = $UserPath -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
}
$AlreadyInPath = $Entries | Where-Object { $_.TrimEnd('\').ToLowerInvariant() -eq $InstallDir.TrimEnd('\').ToLowerInvariant() }
if (-not $AlreadyInPath) {
    $NewPath = ($Entries + $InstallDir) -join ';'
    [Environment]::SetEnvironmentVariable('Path', $NewPath, 'User')
}

# Register per-user Uninstall entry so Windows Settings -> Apps -> Uninstall works natively.
$UninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MusicTag'
New-Item -Path $UninstallKey -Force | Out-Null
$InstalledBytes = (Get-ChildItem -Path $InstallDir -File | Measure-Object -Property Length -Sum).Sum
$EstimatedKB = [int][Math]::Ceiling($InstalledBytes / 1024)
$UninstallScript = Join-Path $InstallDir 'uninstall.ps1'

Set-ItemProperty -Path $UninstallKey -Name 'DisplayName' -Value 'MusicTag'
Set-ItemProperty -Path $UninstallKey -Name 'DisplayVersion' -Value '0.1.0'
Set-ItemProperty -Path $UninstallKey -Name 'Publisher' -Value 'George Massawe'
Set-ItemProperty -Path $UninstallKey -Name 'URLInfoAbout' -Value 'https://musictag.dev'
Set-ItemProperty -Path $UninstallKey -Name 'InstallLocation' -Value $InstallDir
Set-ItemProperty -Path $UninstallKey -Name 'DisplayIcon' -Value (Join-Path $InstallDir 'musictag-gui.exe')
Set-ItemProperty -Path $UninstallKey -Name 'EstimatedSize' -Value $EstimatedKB -Type DWord
Set-ItemProperty -Path $UninstallKey -Name 'NoModify' -Value 1 -Type DWord
Set-ItemProperty -Path $UninstallKey -Name 'NoRepair' -Value 1 -Type DWord
Set-ItemProperty -Path $UninstallKey -Name 'UninstallString' -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$UninstallScript`""

Write-Host "MusicTag installed cleanly to: $InstallDir" -ForegroundColor Green
Write-Host "  Start Menu: MusicTag"
Write-Host "  CLI:        musictag (available in new terminals)"
Write-Host "  Uninstall:  Windows Settings -> Apps -> MusicTag (or run uninstall.ps1)"
