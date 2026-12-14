# Shared helpers for the compute-node scripts (Windows PowerShell 5.1+).
$ErrorActionPreference = 'Stop'
$NodeDir = Split-Path -Parent $PSScriptRoot
Set-Location $NodeDir
if (-not (Test-Path '.env')) { throw 'Missing .env: copy .env.example to .env and edit it first.' }

function Get-EnvValue([string]$Name) {
  $line = Get-Content '.env' | Where-Object { $_ -match "^$Name=" } | Select-Object -Last 1
  if ($null -eq $line) { return '' }
  return ($line -replace "^$Name=", '').Trim().Trim('"')
}

$ComposeArgs = @('compose', '-f', 'docker-compose.yml')
if ((Get-EnvValue 'COMPUTE_GPU') -eq 'nvidia') { $ComposeArgs += @('-f', 'docker-compose.gpu.yml') }

function Invoke-Compose { param([Parameter(ValueFromRemainingArguments = $true)] $Rest) & docker @ComposeArgs @Rest; if ($LASTEXITCODE -ne 0) { throw "docker compose $Rest failed" } }
