<#
.SYNOPSIS
    Packages a standalone Windows Portable ZIP for ApiOTeam.
    Includes ApiOTeam.exe, the apioteam.portable marker file (which activates
    self-contained local SQLite storage inside ./data/ next to the executable),
    LICENSE (AGPL-3.0), and README.md.
#>
param(
    [string]$Version = "0.1.0",
    [string]$BinaryPath = "target\release\apioteam.exe",
    [string]$OutputDir = "dist-portable"
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $BinaryPath)) {
    throw "Release binary not found at '$BinaryPath'. Run 'pnpm tauri build --no-bundle' or 'cargo build --release' first."
}

$StageDir = Join-Path $OutputDir "ApiOTeam-$Version-windows-x64-portable"
if (Test-Path $StageDir) {
    Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

# Copy executable as ApiOTeam.exe (per ADR-008)
Copy-Item $BinaryPath (Join-Path $StageDir "ApiOTeam.exe")
Copy-Item "LICENSE" (Join-Path $StageDir "LICENSE")
Copy-Item "README.md" (Join-Path $StageDir "README.md")

# Create portable mode marker file (detected by crates/apio-storage-sqlite/src/bootstrap.rs)
Set-Content -Path (Join-Path $StageDir "apioteam.portable") -Value "Portable mode enabled: ApiOTeam stores its SQLite database and bootstrap config inside ./data/ next to ApiOTeam.exe." -Encoding UTF8

$ZipPath = Join-Path $OutputDir "ApiOTeam-$Version-windows-x64-portable.zip"
if (Test-Path $ZipPath) {
    Remove-Item -Force $ZipPath
}
Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -CompressionLevel Optimal

$Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "Created portable package: $ZipPath"
Write-Host "SHA-256: $Hash"
