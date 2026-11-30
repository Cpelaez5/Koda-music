# Compila libzuno_vlc.so (ARM64) y el APK de Android para Koda.
#
#   .\scripts\build-android.ps1            -> Debug APK (android\app\build\outputs\apk\debug\app-debug.apk)
#   .\scripts\build-android.ps1 -Release   -> Release APK (y firma si ANDROID_KEYSTORE_PATH está definido)
param(
    [switch]$Release,
    [string]$UpdateRepo = $env:KODA_UPDATE_REPO
)

$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

if (-not $env:ANDROID_HOME) {
    $defaultSdk = Join-Path $env:LOCALAPPDATA "Android\Sdk"
    if (Test-Path $defaultSdk) { $env:ANDROID_HOME = $defaultSdk }
}
if (-not $env:ANDROID_NDK_HOME -and $env:ANDROID_HOME) {
    $ndkDir = Get-ChildItem (Join-Path $env:ANDROID_HOME "ndk") -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending | Select-Object -First 1
    if ($ndkDir) { $env:ANDROID_NDK_HOME = $ndkDir.FullName }
}
if (-not $env:ANDROID_NDK_HOME) {
    throw "No se encontró Android NDK. Define ANDROID_NDK_HOME."
}
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
$env:ANDROID_NDK = $env:ANDROID_NDK_HOME
if (-not $env:ANDROID_JAR) {
    $jar = Get-ChildItem (Join-Path $env:ANDROID_HOME "platforms\android-*\android.jar") -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1
    if ($jar) { $env:ANDROID_JAR = $jar.FullName }
}
$ndkPrebuilt = ($env:ANDROID_NDK_HOME -replace '\\', '/') + "/toolchains/llvm/prebuilt/windows-x86_64"
$ndkSysroot = "$ndkPrebuilt/sysroot"
$clangIncDir = Get-ChildItem "$($env:ANDROID_NDK_HOME)\toolchains\llvm\prebuilt\windows-x86_64\lib\clang\*\include" -Directory -ErrorAction SilentlyContinue |
    Select-Object -First 1
if (-not $env:CLANG_PATH) {
    $env:CLANG_PATH = Join-Path $env:ANDROID_NDK_HOME "toolchains\llvm\prebuilt\windows-x86_64\bin\clang.exe"
}
if (-not $env:C_INCLUDE_PATH -and $clangIncDir) {
    $env:C_INCLUDE_PATH = $clangIncDir.FullName
}
if (-not $env:BINDGEN_EXTRA_CLANG_ARGS) {
    $extra = "--sysroot=$ndkSysroot"
    if ($clangIncDir) { $extra += " -isystem $($clangIncDir.FullName -replace '\\', '/')" }
    $env:BINDGEN_EXTRA_CLANG_ARGS = $extra
}

# Ojo: las variables de [env] en .cargo/config.toml solo se aplican si NO existen en el entorno,
# así que quitarlas aquí no las desactiva (cargo las vuelve a poner). No importa: GGML_*/CMAKE_*
# solo afectan a whisper.cpp, que no se compila para Android, y LIBCLANG_PATH (tools/libclang) es
# justo el libclang de Windows que bindgen necesita en esta máquina para rquickjs-sys.
Remove-Item Env:GGML_NATIVE, Env:GGML_AVX, Env:GGML_AVX2, Env:GGML_FMA, Env:GGML_F16C, `
    Env:CMAKE_MSVC_RUNTIME_LIBRARY, Env:CMAKE_POLICY_DEFAULT_CMP0091, Env:CMAKE_C_FLAGS_RELEASE, Env:CMAKE_CXX_FLAGS_RELEASE `
    -ErrorAction SilentlyContinue

if ($UpdateRepo) {
    $env:KODA_UPDATE_REPO = $UpdateRepo
}

$cargoArgs = @("ndk", "-t", "arm64-v8a", "-P", "26", "-o", "android/app/src/main/jniLibs", "build", "--lib", "--no-default-features", "--features", "android")
if ($Release) {
    $cargoArgs += "--release"
}

& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw "Falló la compilación nativa de Rust (cargo ndk)" }

$gradleTask = if ($Release) { "assembleRelease" } else { "assembleDebug" }
$gradlew = Join-Path $PWD "android\gradlew.bat"
if (-not (Test-Path $gradlew)) {
    throw "Falta android\gradlew.bat"
}

Push-Location (Join-Path $PWD "android")
try {
    & $gradlew $gradleTask --no-daemon
    if ($LASTEXITCODE -ne 0) { throw "Falló Gradle ($gradleTask)" }
} finally {
    Pop-Location
}
