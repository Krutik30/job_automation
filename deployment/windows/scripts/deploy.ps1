<#
  Build and switch to a new release, with a database backup first and an
  automatic switch back to the previous release if the new one is not ready.
    powershell -ExecutionPolicy Bypass -File deployment\windows\scripts\deploy.ps1 [-SkipBuild] [-NoBackup]
#>
param([switch]$SkipBuild, [switch]$NoBackup)
. "$PSScriptRoot\common.ps1"
Assert-Admin
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
$bin = Join-Path $repo 'backend\target\release'

if (-not $SkipBuild) {
  Write-Log 'Building release binaries'
  Push-Location (Join-Path $repo 'backend')
  try { cargo build --release --locked --bins; if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' } } finally { Pop-Location }
}
$exe = Join-Path $bin 'job-search-os-backend.exe'
if (-not (Test-Path $exe)) { throw "Missing $exe" }

$id = Get-Date -Format 'yyyyMMddTHHmmss'
$new = Join-Path $Releases $id
$prev = Get-CurrentRelease
New-Item -ItemType Directory $new | Out-Null
Copy-Item $exe $new
if (Test-Path (Join-Path $bin 'ai_worker.exe')) { Copy-Item (Join-Path $bin 'ai_worker.exe') $new }
Get-ChildItem (Join-Path $repo 'backend\migrations') -Filter '*.sql' | Sort-Object Name | ForEach-Object Name | Set-Content (Join-Path $new 'MIGRATIONS')

if (-not $NoBackup -and $prev) {
  Write-Log 'Database backup before deploying'
  $dump = Invoke-Backup
  $dump | Set-Content (Join-Path $new 'PRE_DEPLOY_BACKUP')
  Write-Log "Backup: $dump"
}

Write-Log "Activating $id (migrations are applied by the backend at start)"
Set-CurrentRelease $new
Restart-Backend
if (Wait-Ready 90) {
  Write-Log "Release $id is ready"
} else {
  Write-Log "Release $id did not become ready"
  if ($prev) {
    Set-CurrentRelease $prev
    Restart-Backend
    if (Wait-Ready 60) { Write-Log "Switched back to $(Split-Path $prev -Leaf)" }
    else { Write-Log "Previous release is not ready either; if migrations ran, restore the backup in $(Join-Path $new 'PRE_DEPLOY_BACKUP') with pg_restore." }
  }
  exit 1
}

Get-ChildItem $Releases -Directory | Sort-Object Name -Descending | Select-Object -Skip $KeepReleases |
  Where-Object { $_.FullName -ne (Get-CurrentRelease) } | Remove-Item -Recurse -Force
