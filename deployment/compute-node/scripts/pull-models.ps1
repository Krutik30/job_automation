# Download the models listed in WORKER_MODELS into this node's Ollama.
# (Models are large: several GB each. Run this yourself when ready.)
. "$PSScriptRoot\common.ps1"
$models = (Get-EnvValue 'WORKER_MODELS').Split(',') | ForEach-Object { $_.Trim() } | Where-Object { $_ }
if (-not $models) { throw 'WORKER_MODELS is empty in .env' }
Invoke-Compose up -d ollama
foreach ($m in $models) { Write-Host "Pulling $m"; Invoke-Compose exec -T ollama ollama pull $m }
