# Auto-actualización en Koda (Windows y Android)

Documento técnico del sistema de detección, verificación e instalación de actualizaciones desde **GitHub Releases**, diseñado para funcionar con un mismo manifiesto `latest.json` tanto en PC (Windows) como en Android.

---

## 1. Visión general

- Módulo principal: `src/update.rs`
- UI en Slint: `UpdateBanner` (encima de la barra de reproducción / minirreproductor) y pestaña **Actualizaciones** en `SettingsView` (`ui/app.slint`).
- Integración en el hilo de UI: `App::{check_updates, download_update, install_update, skip_update, on_update_event}` (`src/lib.rs`).
- Persistencia en `settings.json` (`Settings`):
  - `update_auto: bool` (`true` por defecto): busca actualizaciones al iniciar (máximo cada 6 horas).
  - `update_skipped: String`: versión omitida por el usuario desde el banner ("Omitir"); no vuelve a mostrarse en chequeos silenciosos hasta que salga una versión distinta.
  - `update_last_check: u64`: timestamp Unix (segundos) del último chequeo.

---

## 2. Descubrimiento de versiones (`latest.json` y fallback)

Al comprobar actualizaciones (`update::check_async`), Koda resuelve el origen en este orden:

1. **Variable `KODA_UPDATE_URL`** (en tiempo de ejecución): si está definida, descarga directamente esa URL (admite `https://`, `http://` y `file:///` para pruebas locales sin red).
2. **Repositorio GitHub (`KODA_UPDATE_REPO`)**:
   - Toma `std::env::var("KODA_UPDATE_REPO")` o el valor embebido en compilación (`option_env!("KODA_UPDATE_REPO")`, inyectado por GitHub Actions).
   - Consulta `https://github.com/<owner>/<repo>/releases/latest/download/latest.json` (sin usar la API REST, evitando límites de rate-limit).
   - Si `latest.json` devuelve `404`, hace fallback a `https://api.github.com/repos/<owner>/<repo>/releases/latest`, selecciona el asset por plataforma (`Koda-*-windows-x64-update.zip` o `.apk`) y busca `SHA256SUMS.txt` en el mismo release.

### Esquema de `latest.json`

```json
{
  "version": "0.2.0",
  "notes": "Resumen de cambios del release",
  "windows": {
    "url": "https://github.com/<owner>/<repo>/releases/download/v0.2.0/Koda-0.2.0-windows-x64-update.zip",
    "sha256": "<64 hex chars en minúscula>",
    "size": 15728640
  },
  "android": {
    "url": "https://github.com/<owner>/<repo>/releases/download/v0.2.0/Koda-0.2.0-android-arm64.apk",
    "sha256": "<64 hex chars en minúscula>",
    "size": 25165824,
    "versionCode": 200
  }
}
```

### Comparación SemVer e integridad SHA-256

- **SemVer (`update::parse_version` / `is_newer`)**: implementado en Rust puro. Acepta prefijo `v`/`V`, compara `major.minor.patch` y reglas de pre-release (`1.0.0 > 1.0.0-beta.2`, comparación numérica por segmento).
- **SHA-256 (`update::Sha256`)**: implementación FIPS 180-4 en Rust puro (sin dependencias externas), verificada con vectores NIST. El hash se calcula en streaming mientras se descarga el archivo y se valida antes de extraer o instalar.

---

## 3. Instalación en Windows (en caliente, sin instalador)

Windows no permite sobrescribir un `.exe` en ejecución, pero sí **renombrarlo**:

1. **Verificación previa de permisos**: antes de extraer, Koda comprueba si la carpeta del ejecutable (`exe_dir`) es escribible. Si no lo es (p. ej. `C:\Program Files`), descarga el zip en `paths::updates()` y avisa al usuario dónde quedó para actualización manual.
2. **Descarga y staging**:
   - Descarga en streaming a `paths::updates()/Koda-<ver>.zip` (usando `.part` + validación SHA-256).
   - Extrae con `zip::ZipArchive` en `<exe_dir>/.update-<ver>/` validando `enclosed_name()` contra *Zip Slip* y normalizando si el zip viene envuelto en una carpeta raíz única.
3. **Aplicación (`apply_to_dir` / `apply_and_restart`)**:
   - Renombra `Koda.exe` → `Koda.old.exe` y mueve el nuevo `Koda.exe` a su lugar (con rollback automático si falla).
   - **Preserva `yt-dlp.exe`**: si ya existe un `yt-dlp.exe` junto a `Koda.exe` con fecha de modificación igual o más reciente (actualizado por `yt-dlp -U`), no se sobrescribe.
   - Si el zip trae carpetas o archivos extra (`vlc/`, `tools/`, `LEEME.txt`), respalda los existentes como `*.old` y aplica los nuevos.
4. **Reinicio con instancia única**:
   - Guarda ajustes y detiene `Command::Stop`, asistente y hotkey.
   - Llama a `platform::release_single_instance()` (cierra el handle de `Local\Koda.SingleInstance`).
   - Lanza `Koda.exe --updated <ver>` y cierra la instancia vieja (`slint::quit_event_loop()`).
   - La instancia nueva usa `platform::wait_first_instance(..., 4s)` para adquirir el mutex sin cerrarse prematuramente, limpia `*.old.exe`, `*.old` y `.update-*` (`update::cleanup_old_files()`), y muestra el aviso `"Koda se actualizó a v<ver>"`.

---

## 4. Instalación en Android (`FileProvider` + `REQUEST_INSTALL_PACKAGES`)

En Android, las aplicaciones sin privilegios de sistema no pueden sobreescribirse silenciosamente sin confirmación del usuario:

1. Rust (`src/update.rs` compilado con `target_os = "android"`) lee el bloque `"android"` de `latest.json` (o busca el `.apk` en el último release vía GitHub API), descarga el `.apk` en `paths::updates()` (`context.cacheDir/updates`) y verifica su **SHA-256**.
2. Al iniciar `android_main`, `update::cleanup_old_files()` limpia cualquier `.apk` o `.part` previo pendiente en `paths::updates()`.
3. Al pulsar **Instalar**, `update::apply_and_restart` delega en `crate::android::install_apk()` -> `KodaBridge.installApk()` (`android/app/src/main/java/com/koda/player/KodaBridge.kt`):
   - Comprueba `packageManager.canRequestPackageInstalls()`. Si falta el permiso, abre `Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES` para que el usuario habilite la fuente.
   - Expone el `.apk` descargado mediante `FileProvider` (`${applicationId}.fileprovider`, configurado en `android/app/src/main/res/xml/file_paths.xml`) y abre el instalador nativo (`Intent.ACTION_VIEW`, `application/vnd.android.package-archive`).
   - Android instala la actualización de 1 toque preservando `filesDir`, listas y configuración.
4. **Regla crítica**: todos los APKs publicados en GitHub Releases deben firmarse con el **mismo keystore** y `versionCode` debe crecer estrictamente en cada release (`major * 10000 + minor * 100 + patch`, calculado automáticamente desde `Cargo.toml`).

---

## 5. Pruebas locales y publicación en GitHub

### Prueba local sin GitHub

1. Crea un zip (Windows) o `.apk` (Android) de prueba y un `latest.json` apuntando a `file:///...` o un servidor HTTP local.
2. Ejecuta Koda en Windows con:
   ```powershell
   $env:KODA_UPDATE_URL = "file:///C:/ruta/al/latest.json"
   cargo run
   ```

### Publicación automática con GitHub Actions

El workflow [`.github/workflows/release.yml`](../.github/workflows/release.yml) se dispara al subir un tag `v*` (que debe coincidir con `version` en `Cargo.toml`) o manualmente con `workflow_dispatch`, ejecutando 3 jobs:

1. **`windows-release`** (`windows-latest`):
   - Inyecta `KODA_UPDATE_REPO=${{ github.repository }}` y valida que el tag coincida con `Cargo.toml`.
   - Ejecuta `cargo test`.
   - Empaqueta con `.\package.ps1 -Portable -VlcDir ...` generando `Koda-<ver>-windows-x64-update.zip` y `Koda-<ver>-windows-x64-portable.zip`.
2. **`android-release`** (`ubuntu-latest`):
   - Inyecta `KODA_UPDATE_REPO=${{ github.repository }}` y calcula `versionCode`.
   - Instala `aarch64-linux-android`, `cargo-ndk`, JDK 21, Android SDK/NDK `27.1.12297006` y `libclang-dev`.
   - Ejecuta `cargo test --no-default-features`, compila `libzuno_vlc.so` (`arm64-v8a`) y ensambla `Koda-<ver>-android-arm64.apk` (firmado en `release` si los secrets `ANDROID_KEYSTORE_*` están configurados, o firmado `debug` en caso contrario).
3. **`publish-release`**:
   - Descarga ambos conjuntos de artefactos, genera `SHA256SUMS.txt` unificado y construye `latest.json` (UTF-8 sin BOM) con los bloques `"windows"` y `"android"`.
   - Publica todos los archivos en GitHub Releases.
