<#
.SYNOPSIS
  Collects the files of a release in target\dist: the agents built by GitHub (newest successful
  run of agent-platforms.yml for this commit) plus the phone app built here.
.DESCRIPTION
  The APK is signed here because every version must carry the same signature.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'target\dist'
$sha = git -C $root rev-parse HEAD
$run = gh run list --workflow agent-platforms.yml --commit $sha --status success -L 1 --json databaseId --jq '.[0].databaseId'
if (-not $run) { throw "no successful build of $sha on GitHub" }
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
$raw = Join-Path $dist 'raw'
New-Item -ItemType Directory -Force $raw | Out-Null
gh run download $run -D $raw -p 'rustbox-agent-*'
if ($LASTEXITCODE) { throw 'download failed' }
$phone = Join-Path $root 'target\release\phone'
Copy-Item (Join-Path $phone 'rustbox-phone.apk') $dist
foreach ($d in Get-ChildItem $raw -Directory) {
  $name = $d.Name -replace '^rustbox-agent-', 'rustbox-'
  $dir = Join-Path $raw $name
  New-Item -ItemType Directory -Force $dir | Out-Null
  Get-ChildItem $d.FullName -Recurse -File | Copy-Item -Destination $dir
  Copy-Item -Recurse $phone (Join-Path $dir 'phone')
  foreach ($f in 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'README.md') { Copy-Item (Join-Path $root $f) $dir }
  # Python keeps the executable bit, which Windows does not know
  python (Join-Path $PSScriptRoot 'pack.py') $dir $dist
  if ($LASTEXITCODE) { throw "packing $name failed" }
}
Remove-Item -Recurse -Force $raw
# lines end as on Linux: `sha256sum -c` there takes a carriage return for a part of the name
$sums = Get-ChildItem $dist -File | ForEach-Object { (Get-FileHash $_.FullName).Hash.ToLower() + '  ' + $_.Name + "`n" }
[IO.File]::WriteAllText((Join-Path $dist 'SHA256SUMS.txt'), -join $sums)
Get-ChildItem $dist | Format-Table Name, Length
