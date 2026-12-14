# After updating the project files: rebuild the worker, refresh Ollama, restart.
. "$PSScriptRoot\common.ps1"
Invoke-Compose pull ollama
Invoke-Compose build --pull worker
Invoke-Compose up -d
