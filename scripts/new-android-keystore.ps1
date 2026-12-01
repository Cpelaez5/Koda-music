# Crea la clave permanente con la que se firman los APK de Koda (una sola vez) y deja listo el
# texto para los secretos de GitHub. Con la misma clave en cada release, los teléfonos instalan
# las actualizaciones encima, sin desinstalar.
#
#   .\scripts\new-android-keystore.ps1
#
# Guarda koda-release.keystore FUERA del repositorio (por defecto en tu carpeta de usuario) y
# haz una copia de seguridad: si se pierde, ningún teléfono podrá actualizar a versiones nuevas
# sin desinstalar Koda.
param(
    [string]$OutDir = (Join-Path $env:USERPROFILE "koda-signing"),
    [string]$Alias = "koda"
)
$ErrorActionPreference = "Stop"

$keytool = Get-Command keytool -ErrorAction SilentlyContinue
if (-not $keytool -and $env:JAVA_HOME) { $keytool = Get-Command (Join-Path $env:JAVA_HOME "bin\keytool.exe") -ErrorAction SilentlyContinue }
if (-not $keytool) {
    $jdk = Get-ChildItem "C:\Program Files\Eclipse Adoptium" -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -First 1
    if ($jdk) { $keytool = Get-Command (Join-Path $jdk.FullName "bin\keytool.exe") -ErrorAction SilentlyContinue }
}
if (-not $keytool) { throw "No se encontró keytool (viene con el JDK). Instala un JDK o define JAVA_HOME." }

New-Item -ItemType Directory -Force $OutDir | Out-Null
$keystore = Join-Path $OutDir "koda-release.keystore"
if (Test-Path $keystore) { throw "Ya existe $keystore. No la reemplaces: los APK firmados con ella dejarían de actualizarse." }

$secure = Read-Host "Contraseña para la clave (mínimo 6 caracteres)" -AsSecureString
$confirm = Read-Host "Repite la contraseña" -AsSecureString
$plain = [Runtime.InteropServices.Marshal]::PtrToStringAuto([Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure))
$plain2 = [Runtime.InteropServices.Marshal]::PtrToStringAuto([Runtime.InteropServices.Marshal]::SecureStringToBSTR($confirm))
if ($plain -ne $plain2) { throw "Las contraseñas no coinciden." }
if ($plain.Length -lt 6) { throw "La contraseña debe tener al menos 6 caracteres." }

& $keytool.Source -genkeypair -v -keystore $keystore -alias $Alias -keyalg RSA -keysize 2048 -validity 10000 `
    -storepass $plain -keypass $plain -dname "CN=Koda, O=Koda" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "keytool falló." }
$plain = $null; $plain2 = $null

$b64 = Join-Path $OutDir "koda-release.keystore.base64.txt"
[IO.File]::WriteAllText($b64, [Convert]::ToBase64String([IO.File]::ReadAllBytes($keystore)))

@"

Listo. Clave creada en:
  $keystore
Haz una copia de seguridad de ese archivo y de la contraseña.

Ahora en GitHub: repositorio -> Settings -> Secrets and variables -> Actions -> New repository secret
  ANDROID_KEYSTORE_BASE64   = el contenido de $b64
  ANDROID_KEYSTORE_PASSWORD = la contraseña que acabas de escribir
  ANDROID_KEY_ALIAS         = $Alias
  ANDROID_KEY_PASSWORD      = la misma contraseña

Después borra $b64 (ya no hace falta) y vuelve a lanzar el release.
"@
