<#
  Registers the AI worker on this Windows PC as a Scheduled Task that starts
  at logon and restarts on failure (Option A / C in docs/deployment/OLLAMA_WORKER_SETUP.md).

  Prerequisites (you do these; this script installs nothing):
    - Ollama installed, model pulled, listening on 127.0.0.1:11434 (default).
    - backend\target\release\ai_worker.exe built:  cd backend; cargo build --release --bin ai_worker
    - backend\worker.env filled in from backend\worker.env.example
      (WORKER_API_URL=https://api.your-domain.example, WORKER_ID, WORKER_SECRET).

  Run from the repository root in a normal (non-admin) PowerShell:
    powershell -ExecutionPolicy Bypass -File deployment\windows-worker\install-worker-task.ps1
  Remove with:
    Unregister-ScheduledTask -TaskName "JobSearchOS AI worker" -Confirm:$false

  The worker only makes outbound HTTPS requests; no inbound port, firewall
  rule or port forwarding is needed or wanted.
#>
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$backend = Join-Path $repo 'backend'
$exe = Join-Path $backend 'target\release\ai_worker.exe'
$envFile = Join-Path $backend 'worker.env'

if (-not (Test-Path $exe)) { throw "Build the worker first: cd backend; cargo build --release --bin ai_worker" }
if (-not (Test-Path $envFile)) { throw "Create backend\worker.env from backend\worker.env.example first" }
$content = Get-Content $envFile -Raw
if ($content -notmatch '(?m)^WORKER_API_URL=https://') { throw "WORKER_API_URL in worker.env must be https:// for a remote backend" }
if ($content -notmatch '(?m)^WORKER_SECRET=\S{32,}') { throw "WORKER_SECRET in worker.env is missing or shorter than 32 characters" }

# Only the current user can read the secret file.
icacls $envFile /inheritance:r /grant:r "$($env:USERNAME):(R,W)" | Out-Null

$action = New-ScheduledTaskAction -Execute $exe -WorkingDirectory $backend
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
  -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero) -StartWhenAvailable
Register-ScheduledTask -TaskName 'JobSearchOS AI worker' -Action $action -Trigger $trigger -Settings $settings `
  -Description 'Personal Job Search OS AI worker (outbound HTTPS to the backend; local Ollama)' -Force | Out-Null
Write-Host "Registered. Start now with: Start-ScheduledTask -TaskName 'JobSearchOS AI worker'"
