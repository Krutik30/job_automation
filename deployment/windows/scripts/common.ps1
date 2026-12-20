# Shared settings for the Windows deployment scripts. Dot-sourced, not run.
$ErrorActionPreference = 'Stop'
$AppRoot   = 'C:\JobSearchOS'
$Releases  = Join-Path $AppRoot 'releases'
$Current   = Join-Path $AppRoot 'current'      # folder link to the live release
$ConfigDir = Join-Path $AppRoot 'config'       # holds .env (read by the backend at start)
$BackupDir = Join-Path $AppRoot 'backups'
$TaskName  = 'JobSearchOS backend'
$LocalApi  = 'http://127.0.0.1:3000'
$KeepReleases = 5

function Write-Log($msg) { Write-Host ("{0} {1}" -f (Get-Date -Format s), $msg) }
function Assert-Admin {
  $id = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
  if (-not $id.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Run this in an administrator PowerShell.' }
}
function Wait-Ready([int]$Seconds = 60) {
  for ($i = 0; $i -lt $Seconds; $i += 2) {
    try { if ((Invoke-WebRequest "$LocalApi/api/v1/ready" -UseBasicParsing -TimeoutSec 3).StatusCode -eq 200) { return $true } } catch {}
    Start-Sleep -Seconds 2
  }
  return $false
}
function Get-CurrentRelease {
  if (Test-Path $Current) { return (Get-Item $Current).Target | Select-Object -First 1 }
  return $null
}
function Set-CurrentRelease($target) {
  if (Test-Path $Current) { (Get-Item $Current).Delete() }
  New-Item -ItemType Junction -Path $Current -Target $target | Out-Null
}
function Restart-Backend {
  Stop-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
  Start-Sleep -Seconds 2
  Start-ScheduledTask -TaskName $TaskName
}
# Reads DATABASE_URL from config\.env and returns pieces for pg_dump/pg_restore.
function Get-DbSettings {
  $line = Get-Content (Join-Path $ConfigDir '.env') | Where-Object { $_ -match '^DATABASE_URL=' } | Select-Object -First 1
  if (-not $line) { throw 'DATABASE_URL missing in config\.env' }
  $uri = [Uri]($line -replace '^DATABASE_URL=', '')
  $user, $pass = $uri.UserInfo.Split(':', 2)
  return @{ Host = $uri.Host; Port = $uri.Port; User = [Uri]::UnescapeDataString($user); Password = [Uri]::UnescapeDataString($pass); Db = $uri.AbsolutePath.TrimStart('/') }
}
# Database backup with pg_dump (custom format), verified with pg_restore --list.
function Invoke-Backup {
  $db = Get-DbSettings
  New-Item -ItemType Directory -Force $BackupDir | Out-Null
  $out = Join-Path $BackupDir ("{0}-{1}.dump" -f $db.Db, (Get-Date -Format 'yyyyMMddTHHmmss'))
  $env:PGPASSWORD = $db.Password
  try {
    & pg_dump --format=custom --compress=6 --host=$($db.Host) --port=$($db.Port) --username=$($db.User) --dbname=$($db.Db) --file="$out.partial"
    if ($LASTEXITCODE -ne 0) { throw 'pg_dump failed' }
    & pg_restore --list "$out.partial" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'backup is not readable' }
  } finally { Remove-Item Env:PGPASSWORD -ErrorAction SilentlyContinue }
  Move-Item "$out.partial" $out
  (Get-FileHash $out -Algorithm SHA256).Hash | Set-Content "$out.sha256"
  Get-ChildItem $BackupDir -Filter '*.dump' | Where-Object { $_.LastWriteTime -lt (Get-Date).AddDays(-14) } | Remove-Item
  return $out
}
