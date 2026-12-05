# Installs (or updates) Hush for the current user by downloading the latest
# release's installer and running it silently.
#
#   irm https://raw.githubusercontent.com/vyeos/hush/main/scripts/install.ps1 | iex
#
# To uninstall (same as Settings > Apps > Hush > Uninstall):
#
#   & ([scriptblock]::Create((irm https://raw.githubusercontent.com/vyeos/hush/main/scripts/install.ps1))) -Uninstall
#
# The installer puts Hush in %LOCALAPPDATA%\Programs\Hush and adds a Start
# menu entry, Hush under "Open with" for recordings, `hush` on PATH and
# an entry in Settings > Apps. Nothing here needs administrator rights.

param(
    [switch]$Uninstall,
    # Run this installer instead of downloading the latest one.
    [string]$Installer
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue" # Invoke-WebRequest is far slower with the progress bar

$repo = "vyeos/hush"
$uninstallKey = "Software\Microsoft\Windows\CurrentVersion\Uninstall\{E926D5A0-A055-4AD8-8DD9-8F2311DC8B0A}_is1"

function Get-UninstallEntry {
    foreach ($root in "HKCU:", "HKLM:") {
        $entry = Get-ItemProperty "$root\$uninstallKey" -ErrorAction SilentlyContinue
        if ($entry) { return $entry }
    }
}

if ($Uninstall) {
    Get-Process hush -ErrorAction SilentlyContinue | Stop-Process -Force
    $entry = Get-UninstallEntry
    if (-not $entry) {
        Write-Host "Hush is not installed."
        return
    }
    $uninstaller = $entry.UninstallString.Trim('"')
    Start-Process $uninstaller -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait
    # The uninstaller hands over to a copy of itself and returns early; wait
    # for that copy to finish.
    for ($i = 0; $i -lt 60 -and (Get-UninstallEntry); $i++) { Start-Sleep 1 }
    if (Get-UninstallEntry) { throw "Hush's uninstaller did not finish. Try Settings > Apps > Hush > Uninstall." }
    Write-Host "Hush is uninstalled."
    return
}

if ($env:PROCESSOR_ARCHITECTURE -ne "AMD64") {
    throw "Hush's Windows installer is for x64 PCs only. On this PC, build it from source (see the README)."
}

$temp = Join-Path ([IO.Path]::GetTempPath()) "hush-install-$([guid]::NewGuid())"
New-Item -ItemType Directory $temp | Out-Null
try {
    if (-not $Installer) {
        $Installer = "$temp\hush-windows-x64-setup.exe"
        Write-Host "Downloading Hush..."
        Invoke-WebRequest "https://github.com/$repo/releases/latest/download/hush-windows-x64-setup.exe" -OutFile $Installer -UseBasicParsing
    }

    Write-Host "Installing Hush..."
    $setup = Start-Process $Installer -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CURRENTUSER", "/CLOSEAPPLICATIONS" -Wait -PassThru
    if ($setup.ExitCode -ne 0) { throw "The Hush installer failed (exit code $($setup.ExitCode))." }

    Write-Host ""
    Write-Host "Hush is installed. Open it from the Start menu, or run 'hush' in a new terminal."
    Write-Host "To open recordings in it by default: Settings > Apps > Default apps > Hush, or right-click an audio file > Open with > Choose another app > Hush > Always."
}
finally {
    Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
}
