[CmdletBinding()]
param(
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $Root
try {
    if (-not (Test-Path "node_modules\@astrobox\plugin-v5\bin\astrobox-pack.js")) {
        Write-Host "[1/5] npm install (vendored AstroBox v5 SDK)"
        & npm.cmd install --no-audit --no-fund --install-links
        if ($LASTEXITCODE -ne 0) { throw "npm install failed ($LASTEXITCODE)" }
    } else {
        Write-Host "[1/5] node_modules already installed"
    }

    if (-not $SkipTests) {
        Write-Host "[2/5] core tests (native)"
        & cargo test -p astrolink-getter-core --quiet
        if ($LASTEXITCODE -ne 0) { throw "core tests failed ($LASTEXITCODE)" }
    } else {
        Write-Host "[2/5] core tests skipped"
    }

    Write-Host "[3/5] cargo build --release --target wasm32-wasip2"
    & cargo build --locked --release --target wasm32-wasip2
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }

    $wasm = "target\wasm32-wasip2\release\astrolink_getter_v5.wasm"
    if (-not (Test-Path $wasm)) { throw "missing $wasm" }
    Copy-Item -LiteralPath $wasm -Destination "plugin.wasm" -Force

    Write-Host "[4/5] astrobox-pack (Vite inline + .abp)"
    & npm.cmd run package
    if ($LASTEXITCODE -ne 0) { throw "astrobox-pack failed ($LASTEXITCODE)" }

    $abp = "dist\astrolink-getter-v5-0.2.5.abp"
    Write-Host "[5/5] verify built package"
    & python scripts\verify_abp.py $abp
    if ($LASTEXITCODE -ne 0) { throw "package verification failed ($LASTEXITCODE)" }

    $hash = (Get-FileHash -LiteralPath $abp -Algorithm SHA256).Hash.ToLower()
    $length = (Get-Item -LiteralPath $abp).Length
    Write-Host "built: $abp ($length bytes)"
    Write-Host "sha256: $hash"
} finally {
    Pop-Location
}
