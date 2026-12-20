<#
  One-time setup on a Windows server (administrator PowerShell, from the repository root):
    powershell -ExecutionPolicy Bypass -File deployment\windows\scripts\install.ps1
  Installs nothing from the internet. You install PostgreSQL, Rust, Node
  and (optionally) Caddy and Ollama yourself first; see deployment\windows\README.md.
#>
. "$PSScriptRoot\common.ps1"
Assert-Admin
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path

foreach ($d in $AppRoot, $Releases, $ConfigDir, $BackupDir) { New-Item -ItemType Directory -Force $d | Out-Null }

$envFile = Join-Path $ConfigDir '.env'
if (-not (Test-Path $envFile)) {
  Copy-Item (Join-Path $repo 'deployment\windows\backend.env.example') $envFile
  Write-Log "Created $envFile - fill it in before deploying."
}
# Only Administrators, SYSTEM and LOCAL SERVICE (the backend) can read the config and backups.
foreach ($d in $ConfigDir, $BackupDir) {
  icacls $d /inheritance:r /grant:r 'Administrators:(OI)(CI)F' 'SYSTEM:(OI)(CI)F' | Out-Null
}
icacls $ConfigDir /grant:r 'LOCAL SERVICE:(OI)(CI)R' | Out-Null

# Backend: starts at boot as LOCAL SERVICE, restarts on failure, listens on 127.0.0.1 only.
$action = New-ScheduledTaskAction -Execute (Join-Path $Current 'job-search-os-backend.exe') -WorkingDirectory $ConfigDir
$trigger = New-ScheduledTaskTrigger -AtStartup
$principal = New-ScheduledTaskPrincipal -UserId 'NT AUTHORITY\LOCAL SERVICE' -LogonType ServiceAccount
$settings = New-ScheduledTaskSettingsSet -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero) -StartWhenAvailable
Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Description 'Personal Job Search OS backend' -Force | Out-Null

# Nightly database backup at 02:30 as SYSTEM.
$backupAction = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy Bypass -Command `". '$PSScriptRoot\common.ps1'; Invoke-Backup`""
Register-ScheduledTask -TaskName 'JobSearchOS backup' -Action $backupAction -Trigger (New-ScheduledTaskTrigger -Daily -At 2:30am) `
  -Principal (New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount) -Force | Out-Null

# Warn if PostgreSQL or Ollama listen on anything but loopback.
foreach ($port in 5432, 11434) {
  $open = Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue | Where-Object { $_.LocalAddress -notin '127.0.0.1', '::1' }
  if ($open) { Write-Warning "Port $port listens on $($open.LocalAddress -join ', '). Restrict it to 127.0.0.1 (see README)." }
}
Write-Log 'Install done. Next: fill in config\.env, then run deploy.ps1.'
