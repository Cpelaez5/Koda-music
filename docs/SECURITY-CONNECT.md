# Seguridad de Koda Connect (Control Remoto y Sincronización LAN)

`src/connect.rs` implementa el modo **Control Remoto** y **Sincronización bidireccional** entre Koda para Android y Koda para Windows bajo un modelo **Zero-Trust en red local (LAN)**.

---

## 1. Modelo de amenazas

En redes Wi-Fi domésticas, de oficina o compartidas existen cinco vectores principales contra servicios locales de escritorio:

1. **Ejecución no autorizada en la red local**: otro dispositivo en el mismo Wi-Fi intentando controlar la reproducción, alterar el volumen o modificar listas/historial.
2. **Escucha pasiva y robo de credenciales (sniffing)**: captura de tráfico sin cifrar para robar tokens de sesión o PINs.
3. **Fuerza bruta sobre el PIN de vinculación**: intentos automatizados de adivinar el PIN de 6 dígitos.
4. **Ataques desde el navegador (*CSRF / DNS Rebinding*)**: una página web maliciosa abierta en el navegador del PC intentando enviar peticiones `fetch`/`POST` a `127.0.0.1:39871`.
5. **Inyección de rutas / fuga NTLM en Windows (*UNC Path Injection*)**: envío de rutas tipo `\\atacante\recurso\archivo.mp3` en listas sincronizadas para forzar que Windows autentique por SMB y filtre hashes NetNTLMv2, o *path traversal* (`../../`).

---

## 2. Controles criptográficos y de protocolo

| Capa | Control implementado (`src/connect.rs`) |
| --- | --- |
| **Estado inicial** | **Apagado por defecto** (`connect_enabled: false`). El servidor TCP (`39871`) y el respondedor UDP (`39872`) solo existen mientras el usuario activa explícitamente *Koda Connect* en Ajustes. |
| **Filtro de red** | `is_private_lan_ip()` rechaza en `accept()` y en UDP cualquier IP pública/WAN: solo se aceptan loopback (`127.0.0.1`/`::1`), redes privadas RFC 1918 (`10/8`, `172.16/12`, `192.168/16`), link-local y mallas privadas (`100.64/10`, `fc00::/7`). |
| **Descubrimiento silencioso** | Koda Windows **no** emite *beacons* periódicos. Solo responde por unicast cuando recibe una sonda explícita `KODA_DISCOVER_V1` desde la LAN, con limitación de tasa (`100 ms`). |
| **Vinculación autenticada mutua** | Intercambio efímero **X25519 ECDH** (`ring::agreement::X25519`) combinado con **PBKDF2-HMAC-SHA256 (`100 000` iteraciones)** + **HKDF-SHA256** sobre el PIN de 6 dígitos y la transcripción completa (`client_pk`, `server_pk`, `client_nonce`, `server_salt`). Ambas partes verifican pruebas criptográficas (`client_proof` y `server_proof`) en **tiempo constante** (`ring::constant_time::verify_slices_are_equal`). |
| **Anti-fuerza bruta** | Generación de PIN sin sesgo modular con CSPRNG del sistema (`ring::rand::SystemRandom`), retardo constante en confirmación y **bloqueo automático de 5 minutos + rotación automática del PIN** tras 5 intentos fallidos. |
| **Cifrado autenticado E2E** | Tras vincular, se entrega una clave simétrica aleatoria de **256 bits** envuelta con AEAD. Cada llamada `/v1/rpc` (estado, comandos y sincronización) va cifrada extremo a extremo con **`ChaCha20-Poly1305` AEAD**, nonce aleatorio de 96 bits y `AAD` ligado al `device_id` (petición) y al `nonce` de solicitud (respuesta, evitando *response swapping*). |
| **Anti-replay** | Cada mensaje incluye marca de tiempo Unix (`±90 s` máximo) y par `(session_id, seq)` estrictamente creciente por dispositivo vinculado. |
| **Anti-navegador / DNS Rebinding** | Se rechazan inmediatamente peticiones con cabeceras `Origin`, `Referer` o `Sec-Fetch-*`, métodos distintos de `POST` (incluyendo `OPTIONS` preflight CORS) o sin cabecera `X-Koda-Connect: 1`. |
| **Límites DoS y sanitización** | Timeouts estrictos de lectura/escritura, máximo 8 conexiones concurrentes, tope estricto de `Content-Length` (`16 KB` en pairing, `4 MB` en sync), validación de IDs de YouTube (`^[A-Za-z0-9_-]{6,20}$`), sólo URLs `https://` para miniaturas y **eliminación total de rutas de disco (`PathBuf::new()`)** antes de transmitir o recibir elementos locales (emparejados localmente solo por huella `artista + título`). |
| **Almacenamiento y revocación** | Credenciales guardadas atómicamente en `connect.json` (`0600` en Unix/Android). El botón **Revocar dispositivos** invalida todas las claves al instante y rota el PIN. |

---

## 3. Cómo usarlo

1. **En Koda para Windows**: abre *Ajustes → Control remoto* y activa **Permitir control remoto en red local**. Verás la IP local de tu PC y el **PIN de 6 dígitos**.
2. **En Koda para Android**: abre *Más → Control remoto* (o *Ajustes → Control remoto*), pulsa **Buscar PCs en Wi-Fi** (o escribe la IP), ingresa el **PIN de 6 dígitos** y pulsa **Vincular**.
3. **Control remoto en vivo**: activa **Controlar PC Windows**. La barra sobre el mini-reproductor indicará que estás controlando tu PC; play/pausa, siguiente/anterior, barra de progreso, volumen y selección de canciones sonarán directamente en Koda Windows.
4. **Sincronización bidireccional**: pulsa **Sincronizar ahora** para fusionar sin pérdidas *Mis favoritos*, listas de reproducción personalizadas, artistas seguidos e historial/estadísticas de escucha entre ambos dispositivos.
