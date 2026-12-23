<#
.SYNOPSIS
  Installs the RustBox agent for the current user (no administrator rights).
.DESCRIPTION
  Builds the agent from source (-FromSource) or copies a ready binary (-Binary), puts it in
  -Prefix, creates the data folder and, only when you pass -Autostart, registers "start at login"
  (HKCU Run, through `rustbox-agent.exe --autostart on`). Use -DryRun to see every step without doing it.
  -Uninstall removes autostart and the program folder; the data folder (config, keys) is kept unless -Purge.
.EXAMPLE
  .\tools\setup.ps1 -FromSource -DryRun
  .\tools\setup.ps1 -Binary .\rustbox-agent.exe -Autostart
#>
[CmdletBinding()]
param(
  [string]$Prefix = (Join-Path $env:LOCALAPPDATA 'Programs\RustBox'),
  [string]$DataDir = (Join-Path $env:APPDATA 'RustBox'),
  [string]$Binary,
  [switch]$FromSource,
  [switch]$Autostart,
  [switch]$Uninstall,
  [switch]$Purge,
  [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $Prefix 'rustbox-agent.exe'
$defaultData = Join-Path $env:APPDATA 'RustBox'

function Step([string]$text, [scriptblock]$action) {
  if ($DryRun) { Write-Host "would: $text"; return }
  Write-Host "doing: $text"
  & $action
}

if ($Uninstall) {
  if (Test-Path $dest) {
    Step "remove autostart ($dest --autostart off)" { & $dest --autostart off }
  } else {
    Write-Host "skip : $dest not found, autostart not touched"
  }
  Step "remove $Prefix" { if (Test-Path $Prefix) { Remove-Item -Recurse -Force $Prefix } }
  if ($Purge) { Step "remove data folder $DataDir (config and phone keys)" { if (Test-Path $DataDir) { Remove-Item -Recurse -Force $DataDir } } }
  else { Write-Host "kept : $DataDir (use -Purge to delete it)" }
  return
}

if (-not $Binary -and -not $FromSource) { $FromSource = $true }
if ($FromSource) {
  if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'cargo was not found; install Rust (rustup) or pass -Binary.' }
  Step "build: cargo build --release -p rustbox-agent (in $repo)" {
    Push-Location $repo
    try { cargo build --release -p rustbox-agent; if ($LASTEXITCODE) { throw 'build failed' } } finally { Pop-Location }
  }
  $Binary = Join-Path $repo 'target\release\rustbox-agent.exe'
}
if (-not $DryRun -and -not (Test-Path $Binary)) { throw "binary not found: $Binary" }

Step "create $Prefix" { New-Item -ItemType Directory -Force -Path $Prefix | Out-Null }
Step "copy $Binary -> $dest" { Copy-Item -Force $Binary $dest }
# the phone app the agent hands out over Wi-Fi, when it came with the program
$phone = Join-Path (Split-Path -Parent $Binary) 'phone'
if (Test-Path (Join-Path $phone 'phone.json')) {
  Step "copy $phone -> $Prefix\phone" {
    New-Item -ItemType Directory -Force -Path (Join-Path $Prefix 'phone') | Out-Null
    Copy-Item -Force (Join-Path $phone '*') (Join-Path $Prefix 'phone')
  }
}
Step "create data folder $DataDir" { New-Item -ItemType Directory -Force -Path $DataDir | Out-Null }

if ($Autostart) {
  $extra = @()
  if ($DataDir -ne $defaultData) { $extra = @('--data-dir', $DataDir) }
  if ($DryRun) {
    if (Test-Path $dest) { & $dest --autostart on --dry-run @extra }
    elseif ($Binary -and (Test-Path $Binary)) { & $Binary --autostart on --dry-run @extra }
    else { Write-Host "would: register autostart (HKCU Run value RustBox -> $dest --background)" }
  } else {
    Step "register autostart" { & $dest --autostart on @extra }
  }
} else {
  Write-Host "note : autostart not registered (pass -Autostart, or use the tray menu 'Start with Windows')"
}
Write-Host "start: $dest   (editor: http://127.0.0.1:8765/)"
