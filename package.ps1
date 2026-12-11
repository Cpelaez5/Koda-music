# Arma Koda listo para copiar a cualquier PC con Windows 10/11 (x64), sin instalar nada.
#
#   .\package.ps1             -> dist\Koda + dist\Koda-<ver>-windows-x64-update.zip
#   .\package.ps1 -Portable   -> dist\Koda con TODO incluido + zips update y portable + SHA256SUMS.txt
#
# Contenido portable:
#   Koda.exe            app (runtime de C++ incluido, no necesita Visual C++ Redistributable)
#   yt-dlp.exe          extrae el audio de YouTube (se actualiza solo cada semana)
#   vlc\                motor de audio (libVLC, solo los plugins de audio)
#   tools\node.exe      motor JavaScript que yt-dlp necesita para YouTube
#   tools\ffmpeg.exe    guardar música en MP3/M4A/Opus con etiquetas y carátula
param(
    [switch]$Portable,
    [string]$VlcDir
)
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
Set-Location $PSScriptRoot

$utf8NoBom = [System.Text.UTF8Encoding]::new($false)
$cargoToml = [System.IO.File]::ReadAllText((Join-Path $PSScriptRoot "Cargo.toml"), $utf8NoBom)
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw "No se pudo leer la versión desde Cargo.toml"
}
$version = $Matches[1]

# Through cmd: Windows PowerShell 5.1 turns cargo's warnings on stderr into errors.
$PSNativeCommandUseErrorActionPreference = $false
cmd /c "cargo build --release --bin zuno-vlc"
if ($LASTEXITCODE -ne 0) { throw "La compilación falló" }
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$distRoot = Join-Path $PSScriptRoot "dist"
New-Item -ItemType Directory -Force $distRoot | Out-Null

# Built in a staging folder first: dist\Koda may be the copy that is running right now, and
# deleting files under a running Koda breaks it.
$final = Join-Path $distRoot "Koda"
# A fresh folder each run (an older one may be running too); old ones not in use are cleared.
$stage = Join-Path $distRoot (".build-" + (Get-Date -Format "yyyyMMdd-HHmmss"))
Get-ChildItem $distRoot -Directory -Filter ".build-*" -ErrorAction SilentlyContinue | ForEach-Object {
    $old = $_.FullName
    $inUse = Get-Process Koda -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -and $_.Path.StartsWith($old + "\", [StringComparison]::OrdinalIgnoreCase) } catch { $false } }
    if (-not $inUse) { Remove-Item $old -Recurse -Force -ErrorAction SilentlyContinue }
}
$dist = Join-Path $stage "Koda"
New-Item -ItemType Directory -Force $dist | Out-Null
Copy-Item "target\release\zuno-vlc.exe" (Join-Path $dist "Koda.exe")

$readme = @"
Koda v$version - reproductor de música
=====================================

Doble clic en Koda.exe. No hay que instalar nada.

Esta carpeta trae todo lo que Koda necesita:
  vlc\              motor de audio (VLC)
  yt-dlp.exe        audio de YouTube Music (se actualiza solo cada semana)
  tools\node.exe    lo necesita yt-dlp para YouTube
  tools\ffmpeg.exe  guardar música en MP3, M4A u Opus con etiquetas y carátula

Puedes mover la carpeta completa a donde quieras (por ejemplo a C:\Programas\Koda o a un
pendrive). No separes Koda.exe de las demás carpetas.

Tu configuración, listas y caché se guardan en tu usuario de Windows, no en esta carpeta.

Software libre e independiente bajo licencia GNU GPL v3.0 (sin garantía; uso lícito responsabilidad del usuario):
  https://github.com/Cpelaez5/Koda-music
"@
[System.IO.File]::WriteAllText((Join-Path $dist "LEEME.txt"), $readme, $utf8NoBom)
Copy-Item "LICENSE", "LEGAL.md" $dist -ErrorAction SilentlyContinue

# Lightweight update archive (Koda.exe + LEEME.txt) used by the in-app auto-updater.
$updateZip = Join-Path $distRoot "Koda-$version-windows-x64-update.zip"
if (Test-Path $updateZip) { Remove-Item $updateZip -Force }
Compress-Archive -Path (Join-Path $dist "Koda.exe"), (Join-Path $dist "LEEME.txt") -DestinationPath $updateZip -CompressionLevel Optimal
"Update zip: {0} ({1:N1} MB)" -f $updateZip, ((Get-Item $updateZip).Length / 1MB)

$archives = @($updateZip)

# Downloads a file trying each URL a few times: a mirror being down (gyan.dev answered 503 and
# broke the v0.3.4 build) must not fail a release.
function Get-Download([string[]]$Urls, [string]$OutFile) {
    foreach ($url in $Urls) {
        for ($try = 1; $try -le 3; $try++) {
            try {
                Invoke-WebRequest $url -OutFile $OutFile -UseBasicParsing -TimeoutSec 300
                if ((Get-Item $OutFile).Length -gt 0) { return }
            } catch {
                Write-Warning "Descarga fallida ($try/3) de ${url}: $($_.Exception.Message)"
            }
            Start-Sleep -Seconds (5 * $try)
        }
    }
    throw "No se pudo descargar $(Split-Path $OutFile -Leaf)"
}

if ($Portable) {
    # Downloads are cached here so repeated packaging is fast.
    $cache = Join-Path $env:LOCALAPPDATA "koda-build"
    New-Item -ItemType Directory -Force $cache | Out-Null
    $tools = Join-Path $dist "tools"
    New-Item -ItemType Directory -Force $tools | Out-Null

    # --- VLC: libVLC + audio plugins only ---------------------------------------------------
    $vlcSrc = if ($VlcDir) { $VlcDir } else { Join-Path $env:ProgramFiles "VideoLAN\VLC" }
    if (-not (Test-Path (Join-Path $vlcSrc "libvlc.dll"))) { throw "No se encontró libvlc.dll en '$vlcSrc'. Instala VLC 3 (64 bits) o pasa -VlcDir" }
    $vlc = Join-Path $dist "vlc"
    New-Item -ItemType Directory -Force (Join-Path $vlc "plugins") | Out-Null
    Copy-Item (Join-Path $vlcSrc "libvlc.dll"), (Join-Path $vlcSrc "libvlccore.dll") $vlc
    $keep = "access", "audio_filter", "audio_mixer", "audio_output", "codec", "demux", "keystore", "logger",
            "meta_engine", "misc", "packetizer", "stream_extractor", "stream_filter"
    foreach ($group in $keep) {
        $srcGroup = Join-Path $vlcSrc "plugins\$group"
        if (Test-Path $srcGroup) {
            Copy-Item $srcGroup (Join-Path $vlc "plugins\$group") -Recurse
        }
    }
    # Video encoders and subtitle renderers are dead weight for a music player.
    foreach ($video in "libx265_plugin.dll", "libx264_plugin.dll", "libx26410b_plugin.dll", "libvpx_plugin.dll",
                       "libaom_plugin.dll", "liblibass_plugin.dll", "libschroedinger_plugin.dll", "libtheora_plugin.dll",
                       "libdav1d_plugin.dll", "librav1e_plugin.dll") {
        Remove-Item (Join-Path $vlc "plugins\codec\$video") -ErrorAction SilentlyContinue
    }
    # Rebuild VLC's plugin cache for this set, so it starts fast and finds nothing missing.
    $cacheGen = Join-Path $vlcSrc "vlc-cache-gen.exe"
    if (Test-Path $cacheGen) {
        try {
            $pluginsDir = Join-Path $vlc "plugins"
            cmd /c "`"$cacheGen`" `"$pluginsDir`"" > $null 2>&1
        } catch {}
    }

    # --- yt-dlp -------------------------------------------------------------------------------
    $ytdlp = Join-Path $cache "yt-dlp.exe"
    $installed = Join-Path $env:LOCALAPPDATA "zuno-vlc\bin\yt-dlp.exe"
    $existingYtdlp = Join-Path $final "yt-dlp.exe"
    if (Test-Path $installed) { Copy-Item $installed $ytdlp -Force }
    elseif ((-not (Test-Path $ytdlp)) -and (Test-Path $existingYtdlp)) { Copy-Item $existingYtdlp $ytdlp -Force }
    if (-not (Test-Path $ytdlp)) { Get-Download @("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe") $ytdlp }
    Copy-Item $ytdlp $dist

    # --- Node.js (JavaScript runtime for yt-dlp) ----------------------------------------------
    $node = Join-Path $cache "node.exe"
    $existingNode = Join-Path $final "tools\node.exe"
    if ((-not (Test-Path $node)) -and (Test-Path $existingNode)) { Copy-Item $existingNode $node -Force }
    if (-not (Test-Path $node)) {
        $system = Get-Command node -ErrorAction SilentlyContinue
        if ($system) {
            Copy-Item $system.Source $node
        } else {
            $zip = Join-Path $cache "node.zip"
            Get-Download @("https://nodejs.org/dist/v22.11.0/node-v22.11.0-win-x64.zip") $zip
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            $z = [IO.Compression.ZipFile]::OpenRead($zip)
            $entry = $z.Entries | Where-Object { $_.Name -eq "node.exe" } | Select-Object -First 1
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $node, $true)
            $z.Dispose()
        }
    }
    Copy-Item $node $tools

    # --- ffmpeg (essentials build: MP3, AAC and Opus encoders) --------------------------------
    $ffmpeg = Join-Path $cache "ffmpeg.exe"
    $existingFfmpeg = Join-Path $final "tools\ffmpeg.exe"
    if ((-not (Test-Path $ffmpeg)) -and (Test-Path $existingFfmpeg)) { Copy-Item $existingFfmpeg $ffmpeg -Force }
    if (-not (Test-Path $ffmpeg)) {
        $sysFfmpeg = Get-Command ffmpeg -ErrorAction SilentlyContinue
        if ($sysFfmpeg -and $sysFfmpeg.Source) { Copy-Item $sysFfmpeg.Source $ffmpeg -Force }
    }
    if (-not (Test-Path $ffmpeg)) {
        $zip = Join-Path $cache "ffmpeg.zip"
        Get-Download @(
            "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip",
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"
        ) $zip
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $z = [IO.Compression.ZipFile]::OpenRead($zip)
        $entry = $z.Entries | Where-Object { $_.Name -eq "ffmpeg.exe" } | Select-Object -First 1
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $ffmpeg, $true)
        $z.Dispose()
    }
    Copy-Item $ffmpeg $tools

    $portableZip = Join-Path $distRoot "Koda-$version-windows-x64-portable.zip"
    if (Test-Path $portableZip) { Remove-Item $portableZip -Force }
    Compress-Archive -Path $dist -DestinationPath $portableZip -CompressionLevel Optimal
    "Portable zip: {0} ({1:N0} MB)" -f $portableZip, ((Get-Item $portableZip).Length / 1MB)
    $archives += $portableZip
}

$sumsLines = foreach ($archive in $archives) {
    $hash = (Get-FileHash -Path $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    $name = [System.IO.Path]::GetFileName($archive)
    "$hash *$name"
}
$sumsPath = Join-Path $distRoot "SHA256SUMS.txt"
[System.IO.File]::WriteAllText($sumsPath, (($sumsLines -join "`n") + "`n"), $utf8NoBom)

$size = (Get-ChildItem $dist -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
$running = Get-Process Koda -ErrorAction SilentlyContinue | Where-Object { try { $_.Path -and $_.Path.StartsWith($final + "\", [StringComparison]::OrdinalIgnoreCase) } catch { $false } }
if ($running) {
    "Koda se está ejecutando desde $final; esa carpeta no se tocó. La nueva versión quedó en $dist (y en el zip)."
} elseif (-not $Portable -and (Test-Path $final)) {
    Copy-Item (Join-Path $dist "Koda.exe"), (Join-Path $dist "LEEME.txt") $final -Force
    Remove-Item $stage -Recurse -Force
    "Listo (actualizado en sitio): $final ({0:N0} MB)" -f $size
} else {
    if (Test-Path $final) { Remove-Item $final -Recurse -Force }
    Move-Item $dist $final
    Remove-Item $stage -Recurse -Force
    "Listo: $final ({0:N0} MB)" -f $size
}
