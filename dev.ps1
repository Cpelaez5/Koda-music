# Cierra la app si está abierta, recompila y la vuelve a abrir.
#   .\dev.ps1          -> modo normal
#   .\dev.ps1 -Live    -> además recarga la interfaz (ui/*.slint) en vivo al guardar
param([switch]$Live)
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
Get-Process zuno-vlc -ErrorAction SilentlyContinue | Stop-Process -Force
Set-Location $PSScriptRoot
if ($Live) {
    $env:SLINT_LIVE_PREVIEW = "1"
    cargo run --features live
} else {
    cargo run
}
