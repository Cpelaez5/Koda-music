# Arma Koda listo para copiar a cualquier PC con Windows 10/11 (x64), sin instalar nada.
#
#   .\package.ps1             -> dist\Koda (solo Koda.exe; usa VLC, yt-dlp, Node y ffmpeg del sistema)
#   .\package.ps1 -Portable   -> dist\Koda con TODO incluido + dist\Koda-portable.zip
#
# Contenido portable:
#   Koda.exe            app (runtime de C++ incluido, no necesita Visual C++ Redistributable)
#   yt-dlp.exe          extrae el audio de YouTube (se actualiza solo cada semana)
#   vlc\                motor de audio (libVLC, solo los plugins de audio)
#   tools\node.exe      motor JavaScript que yt-dlp necesita para YouTube
#   tools\ffmpeg.exe    guardar música en MP3/M4A/Opus con etiquetas y carátula
param([switch]$Portable)
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
Set-Location $PSScriptRoot

# Through cmd: Windows PowerShell 5.1 turns cargo's warnings on stderr into errors.
cmd /c "cargo build --release"
if ($LASTEXITCODE -ne 0) { throw "La compilación falló" }
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

# Built in a staging folder first: dist\Koda may be the copy that is running right now, and
# deleting files under a running Koda breaks it.
$final = Join-Path $PSScriptRoot "dist\Koda"
# A fresh folder each run (an older one may be running too); old ones not in use are cleared.
$stage = Join-Path $PSScriptRoot ("dist\.build-" + (Get-Date -Format "yyyyMMdd-HHmmss"))
Get-ChildItem (Join-Path $PSScriptRoot "dist") -Directory -Filter ".build-*" -ErrorAction SilentlyContinue | ForEach-Object {
    $old = $_.FullName
    $inUse = Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($old + "\", [StringComparison]::OrdinalIgnoreCase) }
    if (-not $inUse) { Remove-Item $old -Recurse -Force -ErrorAction SilentlyContinue }
}
$dist = Join-Path $stage "Koda"
New-Item -ItemType Directory -Force $dist | Out-Null
Copy-Item "target\release\zuno-vlc.exe" (Join-Path $dist "Koda.exe")

if ($Portable) {
    # Downloads are cached here so repeated packaging is fast.
    $cache = Join-Path $env:LOCALAPPDATA "koda-build"
    New-Item -ItemType Directory -Force $cache | Out-Null
    $tools = Join-Path $dist "tools"
    New-Item -ItemType Directory -Force $tools | Out-Null

    # --- VLC: libVLC + audio plugins only ---------------------------------------------------
    $vlcSrc = Join-Path $env:ProgramFiles "VideoLAN\VLC"
    if (-not (Test-Path (Join-Path $vlcSrc "libvlc.dll"))) { throw "Instala VLC 3 (64 bits) en esta PC para empaquetarlo" }
    $vlc = Join-Path $dist "vlc"
    New-Item -ItemType Directory -Force (Join-Path $vlc "plugins") | Out-Null
    Copy-Item (Join-Path $vlcSrc "libvlc.dll"), (Join-Path $vlcSrc "libvlccore.dll") $vlc
    $keep = "access", "audio_filter", "audio_mixer", "audio_output", "codec", "demux", "keystore", "logger",
            "meta_engine", "misc", "packetizer", "stream_extractor", "stream_filter"
    foreach ($group in $keep) {
        Copy-Item (Join-Path $vlcSrc "plugins\$group") (Join-Path $vlc "plugins\$group") -Recurse
    }
    # Video encoders and subtitle renderers are dead weight for a music player.
    foreach ($video in "libx265_plugin.dll", "libx264_plugin.dll", "libx26410b_plugin.dll", "libvpx_plugin.dll",
                       "libaom_plugin.dll", "liblibass_plugin.dll", "libschroedinger_plugin.dll", "libtheora_plugin.dll",
                       "libdav1d_plugin.dll", "librav1e_plugin.dll") {
        Remove-Item (Join-Path $vlc "plugins\codec\$video") -ErrorAction SilentlyContinue
    }
    # Rebuild VLC's plugin cache for this set, so it starts fast and finds nothing missing.
    $cacheGen = Join-Path $vlcSrc "vlc-cache-gen.exe"
    if (Test-Path $cacheGen) { & $cacheGen (Join-Path $vlc "plugins") | Out-Null }

    # --- yt-dlp -------------------------------------------------------------------------------
    $ytdlp = Join-Path $cache "yt-dlp.exe"
    $installed = Join-Path $env:LOCALAPPDATA "zuno-vlc\bin\yt-dlp.exe"
    if (Test-Path $installed) { Copy-Item $installed $ytdlp -Force }
    if (-not (Test-Path $ytdlp)) { Invoke-WebRequest "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe" -OutFile $ytdlp }
    Copy-Item $ytdlp $dist

    # --- Node.js (JavaScript runtime for yt-dlp) ----------------------------------------------
    $node = Join-Path $cache "node.exe"
    if (-not (Test-Path $node)) {
        $system = Get-Command node -ErrorAction SilentlyContinue
        if ($system) {
            Copy-Item $system.Source $node
        } else {
            $zip = Join-Path $cache "node.zip"
            Invoke-WebRequest "https://nodejs.org/dist/v22.11.0/node-v22.11.0-win-x64.zip" -OutFile $zip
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
    if (-not (Test-Path $ffmpeg)) {
        $zip = Join-Path $cache "ffmpeg.zip"
        Invoke-WebRequest "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip" -OutFile $zip
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $z = [IO.Compression.ZipFile]::OpenRead($zip)
        $entry = $z.Entries | Where-Object { $_.Name -eq "ffmpeg.exe" } | Select-Object -First 1
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $ffmpeg, $true)
        $z.Dispose()
    }
    Copy-Item $ffmpeg $tools

    @"
Koda - reproductor de música
============================

Doble clic en Koda.exe. No hay que instalar nada.

Esta carpeta trae todo lo que Koda necesita:
  vlc\              motor de audio (VLC)
  yt-dlp.exe        audio de YouTube Music (se actualiza solo cada semana)
  tools\node.exe    lo necesita yt-dlp para YouTube
  tools\ffmpeg.exe  guardar música en MP3, M4A u Opus con etiquetas y carátula

Puedes mover la carpeta completa a donde quieras (por ejemplo a C:\Programas\Koda o a un
pendrive). No separes Koda.exe de las demás carpetas.

Tu configuración, listas y caché se guardan en tu usuario de Windows, no en esta carpeta.
"@ | Set-Content (Join-Path $dist "LEEME.txt") -Encoding utf8

    $zipOut = Join-Path $PSScriptRoot "dist\Koda-portable.zip"
    if (Test-Path $zipOut) { Remove-Item $zipOut -Force }
    Compress-Archive -Path $dist -DestinationPath $zipOut -CompressionLevel Optimal
    "Zip: {0} ({1:N0} MB)" -f $zipOut, ((Get-Item $zipOut).Length / 1MB)
}

$size = (Get-ChildItem $dist -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
$running = Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($final + "\", [StringComparison]::OrdinalIgnoreCase) }
if ($running) {
    "Koda se está ejecutando desde $final; esa carpeta no se tocó. La nueva versión quedó en $dist (y en el zip)."
} else {
    if (Test-Path $final) { Remove-Item $final -Recurse -Force }
    Move-Item $dist $final
    Remove-Item $stage -Recurse -Force
    "Listo: $final ({0:N0} MB)" -f $size
}
