# Graceful stop: the worker hands running tasks back to the queue. Models stay.
. "$PSScriptRoot\common.ps1"
Invoke-Compose stop -t 45 worker
Invoke-Compose down
