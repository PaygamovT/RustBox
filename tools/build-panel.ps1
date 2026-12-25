<#
.SYNOPSIS
  Builds the panel for browsers: the editor's exact preview and the demo page.
.DESCRIPTION
  Compiles crates/phone to WebAssembly and puts it, compressed, next to the editor's files
  (crates\editor\assets\panel\panel.wasm.gz, not in git). The next build of the agent embeds it.
  An agent built without it draws a simpler preview. Needs once:
    rustup target add wasm32-unknown-unknown
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
  cargo build --locked --profile web --target wasm32-unknown-unknown -p rustbox-phone --bin panel_web
  if ($LASTEXITCODE) { throw 'the build failed (is the target installed? rustup target add wasm32-unknown-unknown)' }
  $bytes = [IO.File]::ReadAllBytes((Join-Path $root 'target\wasm32-unknown-unknown\web\panel_web.wasm'))
  $out = Join-Path $root 'crates\editor\assets\panel\panel.wasm.gz'
  $file = [IO.File]::Create($out)
  $gzip = New-Object IO.Compression.GZipStream($file, [IO.Compression.CompressionLevel]::Optimal)
  $gzip.Write($bytes, 0, $bytes.Length)
  $gzip.Dispose(); $file.Dispose()
  '{0}: {1:N1} MB, {2:N1} MB unpacked' -f $out, ((Get-Item $out).Length / 1MB), ($bytes.Length / 1MB)
} finally { Pop-Location }
