# Container health, GPU visibility and the last worker log lines.
. "$PSScriptRoot\common.ps1"
Invoke-Compose ps
Write-Host '--- models installed in Ollama'
& docker @ComposeArgs exec -T ollama ollama list
if ((Get-EnvValue 'COMPUTE_GPU') -eq 'nvidia') {
  Write-Host '--- GPU seen by the Ollama container'
  & docker @ComposeArgs exec -T ollama nvidia-smi --query-gpu=name,memory.total,memory.used --format=csv
  if ($LASTEXITCODE -ne 0) { Write-Warning 'The GPU is not visible to Docker (see TROUBLESHOOTING.md).' }
}
Write-Host '--- worker log (last 30 lines)'
Invoke-Compose logs --tail 30 worker
