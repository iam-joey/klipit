# Installs and starts Clipkit with Docker on Windows. One copy-paste, in PowerShell:
#
#   irm https://PLACEHOLDER-clipkit-install-url/install.ps1 | iex      (the address is not published yet: from a checkout, run  .\scripts\install.ps1 )
#
# The same as install.sh: checks that Docker Desktop is installed and running, makes %USERPROFILE%\clipkit with a compose.yaml and a .env that
# holds a freshly made token, builds and starts Clipkit, and prints the link to open. Run it again to bring Clipkit up to date.
# It also writes clipkit.ps1 there:  .\clipkit.ps1 start | stop | update | logs | status | open | link
#
# NOT TESTED: this was written on a Mac, without a Windows machine to run it on. Read it before you trust it.
#
# Settings (environment variables, all optional): CLIPKIT_DIR, CLIPKIT_PORT, CLIPKIT_IMAGE (PLACEHOLDER: ghcr.io/OWNER/clipkit:latest, not published yet),
# CLIPKIT_REPO (PLACEHOLDER: where the source is fetched from when this is not run from a checkout).
$ErrorActionPreference = "Stop"

$Dir = if ($env:CLIPKIT_DIR) { $env:CLIPKIT_DIR } else { Join-Path $env:USERPROFILE "clipkit" }
$Port = if ($env:CLIPKIT_PORT) { $env:CLIPKIT_PORT } else { "47820" }
$Image = $env:CLIPKIT_IMAGE
$Repo = if ($env:CLIPKIT_REPO) { $env:CLIPKIT_REPO } else { "https://github.com/OWNER/clipkit.git" }
$Here = if ($PSScriptRoot) { $PSScriptRoot } else { "" }

function Stop-With($message) { Write-Host ""; Write-Host $message -ForegroundColor Red; Write-Host ""; exit 1 }

# ---- Docker ----
if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
  Stop-With "Clipkit runs inside Docker, and Docker is not installed on this computer.`nInstall Docker Desktop first: https://www.docker.com/products/docker-desktop/`nThen run this again."
}
docker info *> $null
if ($LASTEXITCODE -ne 0) {
  Stop-With "Docker is installed but not running.`nOpen Docker Desktop, wait until it says it is running, then run this again."
}
docker compose version *> $null
if ($LASTEXITCODE -ne 0) {
  Stop-With "Docker is running but it has no `"compose`" part.`nUpdate Docker Desktop: https://docs.docker.com/compose/install/"
}

# ---- the folder, the token, the compose file ----
New-Item -ItemType Directory -Force -Path $Dir | Out-Null
Set-Location $Dir

function New-Random($length) {
  $bytes = New-Object byte[] ($length / 2)
  [System.Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
  -join ($bytes | ForEach-Object { $_.ToString("x2") })
}

if (-not (Test-Path .env)) {
  $lines = @(
    "# Made by install.ps1. The token is the password for your Clipkit link; keep this file private.",
    "CLIPKIT_TOKEN=$(New-Random 40)",
    "CLIPKIT_SECRETS_PASSPHRASE=$(New-Random 48)",
    "CLIPKIT_PORT=$Port"
  )
  if ($Image) { $lines += "CLIPKIT_IMAGE=$Image" }
  Set-Content -Path .env -Value $lines -Encoding ascii
}
function Set-Var($name, $value) {
  $lines = Get-Content .env
  if ($lines -match "^$name=") { $lines = $lines -replace "^$name=.*", "$name=$value" } else { $lines += "$name=$value" }
  Set-Content -Path .env -Value $lines -Encoding ascii
}
if ($env:CLIPKIT_PORT) { Set-Var "CLIPKIT_PORT" $Port }
if ($Image) { Set-Var "CLIPKIT_IMAGE" $Image }

# Where the app is built from, when no published image is used.
if ($Here -and (Test-Path (Join-Path $Here "..\docker\Dockerfile"))) {
  $Src = (Resolve-Path (Join-Path $Here "..")).Path
} elseif (Test-Path (Join-Path $Dir "src\docker\Dockerfile")) {
  $Src = Join-Path $Dir "src"
} else {
  $Src = Join-Path $Dir "src"
  if (-not $Image) {
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Stop-With "git is needed to fetch Clipkit's source (there is no published image yet). Install git, or run this from a downloaded copy of Clipkit." }
    git clone --depth 1 $Repo $Src
    if ($LASTEXITCODE -ne 0) { Stop-With "Could not fetch $Repo. (Until the project is public, run this from a checkout: .\scripts\install.ps1)" }
  }
}
$SrcForCompose = $Src -replace '\\', '/'

@"
# Made by install.ps1 (made again each time it runs: change settings in .env, not here).
services:
  clipkit:
    # PLACEHOLDER image name: nothing is published at ghcr.io/OWNER/clipkit yet. Without CLIPKIT_IMAGE, the app is built from the source below.
    image: `${CLIPKIT_IMAGE:-clipkit:local}
    build:
      context: $SrcForCompose
      dockerfile: docker/Dockerfile
    restart: unless-stopped
    ports:
      - "127.0.0.1:`${CLIPKIT_PORT:-47820}:47820"
    volumes:
      - clipkit-data:/data
    environment:
      CLIPKIT_TOKEN: `${CLIPKIT_TOKEN}
      CLIPKIT_SECRETS_PASSPHRASE: `${CLIPKIT_SECRETS_PASSPHRASE:-}
      CLIPKIT_ANTHROPIC_API_KEY: `${CLIPKIT_ANTHROPIC_API_KEY:-}
      CLIPKIT_DEEPGRAM_API_KEY: `${CLIPKIT_DEEPGRAM_API_KEY:-}
      CLIPKIT_OFFLINE_PICKER: `${CLIPKIT_OFFLINE_PICKER:-}
volumes:
  clipkit-data:
"@ | Set-Content -Path compose.yaml -Encoding ascii

# ---- the clipkit command ----
@'
# Controls Clipkit: .\clipkit.ps1 start | stop | update | logs | status | open | link
param([string]$Action = "help")
Set-Location $PSScriptRoot
function Get-Env($name) { ((Get-Content .env) | Where-Object { $_ -like "$name=*" } | Select-Object -First 1) -replace "^$name=", "" }
function Get-Link { "http://localhost:$(Get-Env CLIPKIT_PORT)/?token=$(Get-Env CLIPKIT_TOKEN)" }
switch ($Action) {
  "start" { docker compose --project-name clipkit up -d; Get-Link }
  "stop" { docker compose --project-name clipkit down; "Clipkit is stopped. Your videos and settings are kept. Start it again with: .\clipkit.ps1 start" }
  "update" {
    if (Get-Env CLIPKIT_IMAGE) { docker compose --project-name clipkit pull } elseif (Test-Path src\.git) { git -C src pull --ff-only }
    docker compose --project-name clipkit up -d --build; Get-Link
  }
  "logs" { docker compose --project-name clipkit logs -f --tail 100 }
  "status" { docker compose --project-name clipkit ps }
  "link" { Get-Link }
  "open" { Start-Process (Get-Link) }
  default { "Usage: .\clipkit.ps1 start | stop | update | logs | status | open | link" }
}
'@ | Set-Content -Path clipkit.ps1 -Encoding ascii

# ---- start ----
Write-Host "Starting Clipkit (the first time this builds the app: expect 10 to 30 minutes) ..."
if ($Image) {
  docker compose --project-name clipkit pull
  if ($LASTEXITCODE -ne 0) { Write-Host "(Could not pull $Image: using the copy on this computer, if there is one.)" }
  docker compose --project-name clipkit up -d
} else {
  docker compose --project-name clipkit up -d --build
}
if ($LASTEXITCODE -ne 0) { Stop-With "Docker could not start Clipkit. See the messages above." }

$port = ((Get-Content .env) | Where-Object { $_ -like "CLIPKIT_PORT=*" } | Select-Object -First 1) -replace "^CLIPKIT_PORT=", ""
$token = ((Get-Content .env) | Where-Object { $_ -like "CLIPKIT_TOKEN=*" } | Select-Object -First 1) -replace "^CLIPKIT_TOKEN=", ""
$up = $false
for ($i = 0; $i -lt 60; $i++) {
  try { Invoke-WebRequest -UseBasicParsing -Headers @{ Authorization = "Bearer $token" } "http://127.0.0.1:$port/api/health" | Out-Null; $up = $true; break } catch { Start-Sleep -Seconds 2 }
}
if (-not $up) { Stop-With "Clipkit started but does not answer yet. See what it says with:  $Dir\clipkit.ps1 logs" }

Write-Host ""
Write-Host "Clipkit is running. Open this link:"
Write-Host ""
Write-Host "    http://localhost:$port/?token=$token"
Write-Host ""
Write-Host "The first screen asks for an AI key (paste it there; it is kept encrypted in Clipkit's own storage)."
Write-Host "Later:  $Dir\clipkit.ps1 stop | start | update | logs"
