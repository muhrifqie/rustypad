# Hands the service's address and upload token to RustyPad, which takes the file in and deletes it.
param([Parameter(Mandatory)][string]$Address, [string]$TokenFile)
$ErrorActionPreference = 'Stop'
if (-not $TokenFile) { $TokenFile = Join-Path $PSScriptRoot '.dev.vars' }
$token = (Get-Content $TokenFile | Where-Object { $_ -like 'UPLOAD_TOKEN=*' }) -replace '^UPLOAD_TOKEN=', ''
if (-not $token) { throw "UPLOAD_TOKEN tidak ada di $TokenFile" }
$dir = Join-Path $env:APPDATA 'rustypad'
New-Item -ItemType Directory -Force $dir | Out-Null
[IO.File]::WriteAllText((Join-Path $dir 'berbagi-baru.toml'), "address = `"$Address`"`ntoken = `"$token`"`n")
Write-Host "Siap. Tekan Ctrl+Alt+B di RustyPad. Alamat: $Address"
