# Build (first run / after updates) and start the compute node in the background.
. "$PSScriptRoot\common.ps1"
if (-not (Test-Path 'secrets\worker_secret') -or ((Get-Item 'secrets\worker_secret').Length -eq 0)) {
  throw 'Missing secrets\worker_secret: paste the worker secret from Operations into it (one line).'
}
Invoke-Compose up -d --build
Write-Host 'Started. Check with: .\scripts\status.ps1   Pull models with: .\scripts\pull-models.ps1'
