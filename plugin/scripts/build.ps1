param([switch]$Package)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$WslRoot = "/mnt/" + ($Root.Substring(0, 1).ToLower()) + ($Root.Substring(2) -replace '\\', '/')

Write-Host "[1/2] WSL: cargo build --release (wasm32-wasip2)"
wsl -d ubuntu -- bash -lc "cd $WslRoot && cargo build --release"
if ($LASTEXITCODE -ne 0) { throw "cargo build 失败" }

$Dist = Join-Path $Root "dist"
New-Item -ItemType Directory -Force $Dist | Out-Null
Copy-Item (Join-Path $Root "target\wasm32-wasip2\release\astrolink_getter.wasm") (Join-Path $Dist "plugin.wasm") -Force
Copy-Item (Join-Path $Root "manifest.json") (Join-Path $Dist "manifest.json") -Force
Copy-Item (Join-Path $Root "icon.png") (Join-Path $Dist "icon.png") -Force

if ($Package) {
    $zip = Join-Path $Root "astrolink-getter-0.1.0.zip"
    $abp = Join-Path $Root "astrolink-getter-0.1.0.abp"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    if (Test-Path $abp) { Remove-Item $abp -Force }
    Compress-Archive -Path (Join-Path $Dist "*") -DestinationPath $zip -CompressionLevel Optimal
    Move-Item $zip $abp
    Write-Host "打包：$abp"
}
Write-Host "完成：$Dist\plugin.wasm"
