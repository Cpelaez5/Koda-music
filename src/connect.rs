//! Koda Connect: secure LAN remote control and bidirectional library metadata sync.
//!
//! Security model (zero-trust LAN):
//! - Disabled by default (`Settings::connect_enabled == false`).
//! - Accepts connections strictly from loopback or RFC1918 / link-local LAN addresses.
//! - Rejects browser / DNS-rebinding / CSRF requests (`Origin`, `Referer`, `Sec-Fetch-*`, missing
//!   `X-Koda-Connect: 1`) and enforces strict timeouts, concurrency limits, and body size caps.
//! - Mutual authenticated pairing via ephemeral `X25519` ECDH + `PBKDF2-HMAC-SHA256` (100k iter)
//!   + `HKDF-SHA256` over a 6-digit CSPRNG PIN, with 5-attempt lockout & automatic PIN rotation.
//! - All post-pairing RPC requests and responses are encrypted and authenticated end-to-end with
//!   256-bit `ChaCha20-Poly1305` AEAD, bound AAD, 90s timestamp window, and monotonic `(session, seq)`
//!   replay protection.
//! - Never accepts or exposes filesystem paths across the network (eliminating path traversal and
//!   Windows UNC/NTLM leak vectors): local tracks are matched exclusively by `(artist, title)`
//!   fingerprint against each device's own indexed library.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519};
use ring::hkdf::{KeyType, Salt, HKDF_SHA256};
use ring::hmac;
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use crate::follow::Followed;
use crate::playlists::{Item, Playlist};
use crate::stats::Listen;

pub const DEFAULT_TCP_PORT: u16 = 39871;
pub const DISCOVERY_UDP_PORT: u16 = 39872;

const DISCOVER_MAGIC: &[u8] = b"KODA_DISCOVER_V1";
const HEADER_PROTOCOL: &str = "x-koda-connect";
const PBKDF2_ITERATIONS: u32 = 100_000;
const MAX_PAIR_BODY: usize = 16 * 1024;
const MAX_RPC_BODY: usize = 4 * 1024 * 1024;
/// Every paired device (16) may ask at the same moment, some for a cover too.
const MAX_CONCURRENT_CONNS: usize = 32;
const MAX_FAILED_PIN_ATTEMPTS: u32 = 5;
const LOCKOUT_DURATION: Duration = Duration::from_secs(300);
const CHALLENGE_TTL: Duration = Duration::from_secs(45);
const TIMESTAMP_SKEW_SECS: u64 = 90;

const MAX_STR_LEN: usize = 512;
const MAX_PLAYLISTS: usize = 200;
const MAX_ITEMS_PER_PLAYLIST: usize = 5_000;
const MAX_FOLLOWED: usize = 2_000;
const MAX_LISTENS: usize = 25_000;

struct Len32;
impl KeyType for Len32 {
    fn len(&self) -> usize {
        32
    }
}

// ---------------------------------------------------------------------------------------------
// Persistent configuration & credentials
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairedPeer {
    pub device_id: String,
    pub device_name: String,
    pub key_b64: String,
    pub paired_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedTarget {
    pub host_id: String,
    pub host_name: String,
    pub addr: String,
    pub device_id: String,
    pub key_b64: String,
    /// A phone (no USB cable leads to it, and its address changes often).
    #[serde(default)]
    pub phone: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectStore {
    pub host_id: String,
    pub host_name: String,
    pub pin: String,
    pub peers: Vec<PairedPeer>,
    pub target: Option<SavedTarget>,
}

impl Default for ConnectStore {
    fn default() -> Self {
        Self {
            host_id: random_hex(8),
            host_name: default_device_name(),
            pin: generate_pin(),
            peers: Vec::new(),
            target: None,
        }
    }
}

fn store_path() -> PathBuf {
    // Tests pair, rotate PINs and revoke devices: they must never touch the real pairings.
    #[cfg(test)]
    return std::env::temp_dir().join(format!("koda-connect-test-{}.json", std::process::id()));
    #[cfg(not(test))]
    crate::paths::config().join("connect.json")
}

impl ConnectStore {
    pub fn load() -> Self {
        let mut store: Self = std::fs::read(store_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if store.host_id.len() < 8 {
            store.host_id = random_hex(8);
        }
        // A phone goes by the name it has in Android's settings, today's.
        if store.host_name.trim().is_empty() || cfg!(target_os = "android") {
            store.host_name = default_device_name();
        }
        if store.pin.len() != 6 || !store.pin.chars().all(|c| c.is_ascii_digit()) {
            store.pin = generate_pin();
        }
        store
    }

    pub fn save(&self) {
        let p = store_path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let tmp = p.with_extension("json.tmp");
            if write_private_file(&tmp, &bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }

    pub fn rotate_pin(&mut self) -> String {
        self.pin = generate_pin();
        self.save();
        self.pin.clone()
    }

    pub fn revoke_all_peers(&mut self) {
        self.peers.clear();
        self.pin = generate_pin();
        self.save();
    }
}

fn write_private_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(bytes)
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}

pub fn default_device_name() -> String {
    #[cfg(target_os = "android")]
    if let Some(name) = crate::android::device_name().map(|n| sanitize_str(&n, 48)).filter(|n| !n.is_empty()) {
        return name;
    }
    if cfg!(target_os = "android") {
        return "Koda Android".into();
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .map(|s| sanitize_str(&s, 48))
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Koda Windows".into())
}

// ---------------------------------------------------------------------------------------------
// Cryptographic helpers
// ---------------------------------------------------------------------------------------------

fn rng() -> &'static SystemRandom {
    static RNG: std::sync::OnceLock<SystemRandom> = std::sync::OnceLock::new();
    RNG.get_or_init(SystemRandom::new)
}

fn compute_proof_tag(proof_key: &[u8; 32], label: &[u8]) -> [u8; 32] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, proof_key);
    let tag = hmac::sign(&key, label);
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

fn verify_proof_tag(proof_key: &[u8; 32], label: &[u8], provided: &[u8]) -> Result<(), ()> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, proof_key);
    hmac::verify(&key, label, provided).map_err(|_| ())
}

fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    rng().fill(buf).map_err(|_| "Fallo del generador criptográfico del sistema".into())
}

fn random_hex(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    let _ = rng().fill(&mut buf);
    let mut out = String::with_capacity(byte_len * 2);
    for b in buf {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Unbiased 6-digit PIN (`100000..=999999`) via CSPRNG rejection sampling.
pub fn generate_pin() -> String {
    let mut buf = [0u8; 4];
    let range: u32 = 900_000;
    let limit: u32 = u32::MAX - (u32::MAX % range);
    loop {
        if rng().fill(&mut buf).is_err() {
            return "482917".into();
        }
        let val = u32::from_le_bytes(buf);
        if val < limit {
            return format!("{:06}", 100_000 + (val % range));
        }
    }
}

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn derive_pairing_keys(
    pin: &str,
    ecdh_shared: &[u8; 32],
    client_pk: &[u8],
    server_pk: &[u8],
    client_nonce: &[u8],
    server_salt: &[u8],
) -> Result<([u8; 32], [u8; 32], [u8; 32]), String> {
    let mut pin_key = [0u8; 32];
    pbkdf2::derive(
        PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PBKDF2_ITERATIONS).unwrap(),
        server_salt,
        pin.trim().as_bytes(),
        &mut pin_key,
    );

    let mut ikm = Vec::with_capacity(16 + 32 + client_pk.len() + server_pk.len() + client_nonce.len() + server_salt.len());
    ikm.extend_from_slice(b"KODA-PAIR-V1");
    ikm.extend_from_slice(ecdh_shared);
    ikm.extend_from_slice(client_pk);
    ikm.extend_from_slice(server_pk);
    ikm.extend_from_slice(client_nonce);
    ikm.extend_from_slice(server_salt);

    let prk = Salt::new(HKDF_SHA256, &pin_key).extract(&ikm);
    let expand32 = |label: &[u8]| -> Result<[u8; 32], String> {
        let mut out = [0u8; 32];
        prk.expand(&[label], Len32)
            .and_then(|okm| okm.fill(&mut out))
            .map_err(|_| "Error derivando claves HKDF".to_string())?;
        Ok(out)
    };
    Ok((expand32(b"client-proof")?, expand32(b"server-proof")?, expand32(b"wrap-key")?))
}

fn aead_seal(key_bytes: &[u8; 32], aad_str: &str, plaintext: &[u8]) -> Result<(String, String), String> {
    let unbound = UnboundKey::new(&CHACHA20_POLY1305, key_bytes).map_err(|_| "Clave AEAD inválida")?;
    let key = LessSafeKey::new(unbound);
    let mut nonce_bytes = [0u8; 12];
    fill_random(&mut nonce_bytes)?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut buf = plaintext.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::from(aad_str.as_bytes()), &mut buf)
        .map_err(|_| "Fallo cifrando mensaje")?;
    Ok((B64.encode(nonce_bytes), B64.encode(buf)))
}

fn aead_open(key_bytes: &[u8; 32], nonce_b64: &str, aad_str: &str, ciphertext_b64: &str) -> Result<Vec<u8>, String> {
    let nonce_vec = B64.decode(nonce_b64).map_err(|_| "Nonce inválido")?;
    let nonce_bytes: [u8; 12] = nonce_vec.try_into().map_err(|_| "Tamaño de nonce inválido")?;
    let mut buf = B64.decode(ciphertext_b64).map_err(|_| "Texto cifrado inválido")?;
    let unbound = UnboundKey::new(&CHACHA20_POLY1305, key_bytes).map_err(|_| "Clave AEAD inválida")?;
    let key = LessSafeKey::new(unbound);
    let plain = key
        .open_in_place(Nonce::assume_unique_for_key(nonce_bytes), Aad::from(aad_str.as_bytes()), &mut buf)
        .map_err(|_| "Autenticación criptográfica rechazada (clave inválida o mensaje alterado)")?;
    Ok(plain.to_vec())
}

fn decode_key32(b64: &str) -> Result<[u8; 32], String> {
    let raw = B64.decode(b64).map_err(|_| "Clave codificada inválida")?;
    raw.try_into().map_err(|_| "Longitud de clave inválida".into())
}

// ---------------------------------------------------------------------------------------------
// Network & input validation helpers
// ---------------------------------------------------------------------------------------------

/// Strictly allows loopback and private LAN / link-local addresses (blocks public WAN traffic).
pub fn is_private_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                // Carrier-grade NAT / Tailscale / WireGuard local mesh (`100.64.0.0/10`)
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_lan_ip(IpAddr::V4(v4));
            }
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // Unique Local (fc00::/7)
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // Link-Local (fe80::/10)
        }
    }
}

/// This device's address on the home network. With a VPN on, the default route goes through the
/// VPN, so the real network cards (wifi, cable) are asked first.
pub fn local_lan_ip() -> Option<Ipv4Addr> {
    lan_ips().into_iter().next().or_else(routed_ip)
}

/// How good an interface is for reaching other devices at home (0: not usable).
fn lan_score(ip: Ipv4Addr, wifi: bool, wired: bool, gateway: bool) -> u8 {
    if !ip.is_private() || !(wifi || wired) {
        return 0;
    }
    // Virtual switches (Hyper-V, WSL, VirtualBox) look like cable but lead nowhere.
    1 + if gateway { 4 } else { 0 } + if wifi { 1 } else { 0 }
}

/// Addresses on real network cards, best first.
#[cfg(windows)]
fn lan_ips() -> Vec<Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    const ETHERNET: u32 = 6;
    const WIFI: u32 = 71;
    const UP: i32 = 1;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;

    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut found: Vec<(u8, Ipv4Addr)> = Vec::new();
    for _ in 0..3 {
        // u64s keep the buffer aligned for the structures Windows writes in it.
        let mut buffer = vec![0u64; size as usize / 8 + 1];
        let first = buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        // SAFETY: `size` is at most the buffer's length in bytes.
        let status = unsafe { GetAdaptersAddresses(AF_INET as u32, flags, std::ptr::null(), first, &mut size) };
        if status == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if status != 0 {
            break;
        }
        let mut adapter = first as *const IP_ADAPTER_ADDRESSES_LH;
        // SAFETY: on success Windows filled a linked list that lives in `buffer`, which outlives
        // this loop; every pointer followed is checked for null.
        unsafe {
            while let Some(a) = adapter.as_ref() {
                if a.OperStatus == UP {
                    let mut unicast = a.FirstUnicastAddress;
                    while let Some(u) = unicast.as_ref() {
                        let addr = u.Address.lpSockaddr;
                        if !addr.is_null() && (*addr).sa_family == AF_INET {
                            let raw = (*(addr as *const SOCKADDR_IN)).sin_addr.S_un.S_addr;
                            let ip = Ipv4Addr::from(raw.to_ne_bytes());
                            let score = lan_score(ip, a.IfType == WIFI, a.IfType == ETHERNET, !a.FirstGatewayAddress.is_null());
                            if score > 0 {
                                found.push((score, ip));
                            }
                        }
                        unicast = u.Next;
                    }
                }
                adapter = a.Next;
            }
        }
        break;
    }
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found.into_iter().map(|(_, ip)| ip).collect()
}

/// Addresses on real network cards, best first: wifi, its hotspot, then cable. A VPN is `tun…`,
/// mobile data `rmnet…`/`ccmni…`: neither reaches the devices at home.
#[cfg(target_os = "android")]
fn lan_ips() -> Vec<Ipv4Addr> {
    let mut found: Vec<(u8, Ipv4Addr)> = Vec::new();
    // SAFETY: the list getifaddrs returns is valid until freeifaddrs; pointers are null-checked.
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return Vec::new();
        }
        let mut next = list as *const libc::ifaddrs;
        while let Some(i) = next.as_ref() {
            let up = i.ifa_flags as i32 & libc::IFF_UP != 0;
            if up && !i.ifa_name.is_null() && !i.ifa_addr.is_null() && (*i.ifa_addr).sa_family as i32 == libc::AF_INET {
                let name = std::ffi::CStr::from_ptr(i.ifa_name).to_string_lossy();
                let ip = Ipv4Addr::from((*(i.ifa_addr as *const libc::sockaddr_in)).sin_addr.s_addr.to_ne_bytes());
                let wifi = name.starts_with("wlan") || name.starts_with("swlan") || name.starts_with("ap");
                let score = lan_score(ip, wifi, name.starts_with("eth"), name.starts_with("wlan"));
                if score > 0 {
                    found.push((score, ip));
                }
            }
            next = i.ifa_next;
        }
        libc::freeifaddrs(list);
    }
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found.into_iter().map(|(_, ip)| ip).collect()
}

#[cfg(not(any(windows, target_os = "android")))]
fn lan_ips() -> Vec<Ipv4Addr> {
    Vec::new()
}

fn routed_ip() -> Option<Ipv4Addr> {
    // Connecting a UDP socket does not send packets; the OS routing table picks our primary LAN IP.
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.168.1.1:80").or_else(|_| sock.connect("10.0.0.1:80")).or_else(|_| sock.connect("1.1.1.1:80")).ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_unspecified() => Some(v4),
        _ => None,
    }
}

pub fn sanitize_str(input: &str, max_chars: usize) -> String {
    input
        .chars()
        // Nor the invisible marks that turn a text around: a name must read as it was written.
        .filter(|c| !c.is_control() && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn is_valid_yt_id(id: &str) -> bool {
    (6..=20).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Strips filesystem paths and bounds lengths before any playlist/history data crosses the LAN.
pub fn sanitize_bundle(mut bundle: SyncBundle) -> SyncBundle {
    bundle.playlists.truncate(MAX_PLAYLISTS);
    for pl in &mut bundle.playlists {
        pl.name = sanitize_str(&pl.name, 120);
        pl.items.truncate(MAX_ITEMS_PER_PLAYLIST);
        pl.items.retain_mut(sanitize_item_in_place);
    }
    bundle.followed.truncate(MAX_FOLLOWED);
    for f in &mut bundle.followed {
        f.name = sanitize_str(&f.name, 120);
        f.channel = f.channel.take().map(|c| sanitize_str(&c, 64)).filter(|c| !c.is_empty());
        f.image = f.image.take().map(|u| sanitize_url(&u)).filter(|u| !u.is_empty());
    }
    bundle.followed.retain(|f| !f.name.is_empty());

    bundle.listens.truncate(MAX_LISTENS);
    bundle.listens.retain_mut(|l| {
        l.title = sanitize_str(&l.title, MAX_STR_LEN);
        l.artist = sanitize_str(&l.artist, MAX_STR_LEN);
        l.genre = sanitize_str(&l.genre, 120);
        if !sanitize_item_in_place(&mut l.item) {
            return false;
        }
        // Normalize listen key so local Windows paths never leak onto Android or vice versa.
        l.k = match &l.item {
            Item::YouTube { id, .. } => format!("y:{id}"),
            Item::Local { artist, title, .. } => {
                format!("fp:{}", crate::fingerprint(artist, title))
            }
        };
        l.t > 0 && l.secs.is_finite() && l.secs >= 0.0 && l.secs <= 86_400.0
    });
    bundle
}

pub fn sanitize_url(url: &str) -> String {
    let trimmed = sanitize_str(url, 512);
    if trimmed.starts_with("https://") {
        trimmed
    } else {
        String::new()
    }
}

fn sanitize_item_in_place(item: &mut Item) -> bool {
    match item {
        Item::Local { path, title, artist, album, duration, art_key } => {
            // Never transmit or accept raw filesystem paths (blocks UNC/NTLM leak & path traversal).
            *path = PathBuf::new();
            *title = sanitize_str(title, MAX_STR_LEN);
            *artist = sanitize_str(artist, MAX_STR_LEN);
            *album = sanitize_str(album, MAX_STR_LEN);
            *art_key = sanitize_str(art_key, 200);
            if !duration.is_finite() || *duration < 0.0 || *duration > 86_400.0 {
                *duration = 0.0;
            }
            !title.is_empty()
        }
        Item::YouTube { id, title, artist, album, duration, thumbnail } => {
            if !is_valid_yt_id(id) {
                return false;
            }
            *title = sanitize_str(title, MAX_STR_LEN);
            *artist = sanitize_str(artist, MAX_STR_LEN);
            *album = sanitize_str(album, MAX_STR_LEN);
            *thumbnail = thumbnail.take().map(|u| sanitize_url(&u)).filter(|u| !u.is_empty());
            if !duration.is_finite() || *duration < 0.0 || *duration > 86_400.0 {
                *duration = 0.0;
            }
            !title.is_empty()
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Wire messages
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiscoveredHost {
    pub host_id: String,
    pub host_name: String,
    pub addr: String,
    pub phone: bool,
}

#[derive(Serialize, Deserialize)]
struct DiscoveryBeacon {
    koda: u8,
    id: String,
    name: String,
    port: u16,
    /// `/v1/hello` only: the PC's LAN address, so a phone found over USB saves that one (and
    /// still falls back to USB whenever the network can't reach it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lan: Option<String>,
    #[serde(default)]
    phone: bool,
}

/// What this Koda is, for those who find it.
const PHONE: bool = cfg!(target_os = "android");

#[derive(Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "lowercase")]
enum PairRequest {
    Init {
        client_pk: String,
        client_nonce: String,
        device_name: String,
    },
    Confirm {
        challenge_id: String,
        client_proof: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
enum PairResponse {
    Challenge {
        challenge_id: String,
        server_pk: String,
        server_salt: String,
    },
    Paired {
        server_proof: String,
        nonce: String,
        wrapped: String,
    },
    Error {
        message: String,
    },
}

#[derive(Serialize, Deserialize)]
struct WrappedCredentials {
    device_id: String,
    device_key_b64: String,
    host_id: String,
    host_name: String,
    #[serde(default)]
    phone: bool,
}

#[derive(Serialize, Deserialize)]
struct EncryptedEnvelope {
    device_id: String,
    nonce: String,
    ciphertext: String,
}

#[derive(Serialize, Deserialize)]
struct EncryptedReply {
    ok: bool,
    #[serde(default)]
    nonce: String,
    #[serde(default)]
    ciphertext: String,
    #[serde(default)]
    error: String,
}

#[derive(Serialize, Deserialize)]
struct InnerRequest {
    ts: u64,
    session_id: u64,
    seq: u64,
    op: RpcRequest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RpcRequest {
    GetState,
    Command(RemoteCmd),
    Sync(SyncBundle),
    /// The current song's cover when it lives in a file on the PC (`RemoteState::cover_key`).
    GetCover,
    /// The thumbnail of a queued song whose cover is in a file on the PC, by its key.
    GetQueueCover(String),
    /// The same friends on both devices. Given only after a yes on this one (`App::pals_asked`).
    Friends { ticket: String, book: Box<crate::friends::Book> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RpcResponse {
    State(RemoteState),
    Ack(RemoteState),
    Synced {
        bundle: SyncBundle,
        summary: SyncCounts,
    },
    /// A square JPEG (base64) for `RemoteState::cover_key`.
    Cover {
        key: String,
        jpeg_b64: String,
    },
    /// Nobody has answered yet: ask again in a moment.
    FriendsWait,
    Friends(Box<crate::friends::Book>),
    Error(String),
}

fn default_remote_rate() -> f32 {
    1.0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RemoteTrackSpec {
    pub yt_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub thumbnail: Option<String>,
}

impl RemoteTrackSpec {
    pub fn sanitized(mut self) -> Option<Self> {
        self.yt_id = self.yt_id.filter(|id| is_valid_yt_id(id));
        self.title = sanitize_str(&self.title, MAX_STR_LEN);
        self.artist = sanitize_str(&self.artist, MAX_STR_LEN);
        self.album = sanitize_str(&self.album, MAX_STR_LEN);
        if !self.duration.is_finite() || self.duration < 0.0 || self.duration > 86_400.0 {
            self.duration = 0.0;
        }
        self.thumbnail = self.thumbnail.map(|u| sanitize_url(&u)).filter(|u| !u.is_empty());
        (!self.title.is_empty() || self.yt_id.is_some()).then_some(self)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RemoteQueueEntry {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub playing: bool,
    pub yt_id: Option<String>,
    pub cover_url: Option<String>,
    /// As `RemoteState::cover_key`, for `GetQueueCover`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_key: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnqueueMode {
    PlayNext,
    AddToQueue,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RemoteState {
    pub host_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: Option<String>,
    /// Set when the cover is in a file on the PC (no URL): an opaque id (a hash, never a path) the
    /// phone asks `GetCover` for whenever it changes.
    #[serde(default)]
    pub cover_key: Option<String>,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat_mode: i32,
    #[serde(default)]
    pub effects: Option<crate::vlc::Effects>,
    #[serde(default = "default_remote_rate")]
    pub rate: f32,
    #[serde(default)]
    pub queue: Vec<RemoteQueueEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RemoteCmd {
    TogglePlay,
    Play,
    Pause,
    Next,
    Previous,
    Seek(f64),
    Volume(f32),
    ToggleShuffle,
    CycleRepeat,
    PlayTrack {
        yt_id: Option<String>,
        title: String,
        artist: String,
        album: String,
        duration: f64,
        thumbnail: Option<String>,
    },
    PlayTracks {
        tracks: Vec<RemoteTrackSpec>,
        start: usize,
        shuffled: bool,
    },
    EnqueueTracks {
        mode: EnqueueMode,
        tracks: Vec<RemoteTrackSpec>,
    },
    QueueActivate(usize),
    QueueRemove(usize),
    QueuePlayNext(usize),
    QueueMove {
        from: usize,
        to: usize,
    },
    QueueClear,
    SetEffects {
        effects: crate::vlc::Effects,
        rate: f32,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SyncBundle {
    pub playlists: Vec<Playlist>,
    pub followed: Vec<Followed>,
    pub listens: Vec<Listen>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct SyncCounts {
    pub playlists: usize,
    pub favorites: usize,
    pub artists: usize,
    pub listens: usize,
}

// ---------------------------------------------------------------------------------------------
// Server (Windows / Host)
// ---------------------------------------------------------------------------------------------

struct PendingChallenge {
    created: Instant,
    device_name: String,
    ecdh_shared: [u8; 32],
    client_pk: [u8; 32],
    server_pk: [u8; 32],
    client_nonce: [u8; 16],
    server_salt: [u8; 16],
}

struct ServerSecurity {
    store: ConnectStore,
    challenges: HashMap<String, PendingChallenge>,
    failed_attempts: u32,
    locked_until: Option<Instant>,
    /// RFC-6479 64-packet sliding-window anti-replay tracker: `device_id -> (session_id, max_seq, seen_bitmap)`.
    replay: HashMap<String, (u64, u64, u64)>,
}

pub type AppRpcHandler = Arc<dyn Fn(RpcRequest) -> RpcResponse + Send + Sync + 'static>;
/// Whether a new device may pair right now. A phone goes to other people's networks: only while its
/// PIN is on screen.
pub type PairGate = Arc<dyn Fn() -> bool + Send + Sync + 'static>;

/// This Koda is being controlled: its own loopback port is its server, not a cable to a PC.
static HOSTING: AtomicBool = AtomicBool::new(false);

pub struct ServerHandle {
    stop: Arc<AtomicBool>,
    port: u16,
    sec: Arc<Mutex<ServerSecurity>>,
}

impl ServerHandle {
    pub fn stop(&self) {
        HOSTING.store(false, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], self.port)),
            Duration::from_millis(80),
        );
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn snapshot_store(&self) -> ConnectStore {
        self.sec.lock().map(|g| g.store.clone()).unwrap_or_default()
    }

    pub fn rotate_pin(&self) -> String {
        if let Ok(mut g) = self.sec.lock() {
            g.challenges.clear();
            g.failed_attempts = 0;
            g.locked_until = None;
            return g.store.rotate_pin();
        }
        generate_pin()
    }

    pub fn revoke_all(&self) -> ConnectStore {
        if let Ok(mut g) = self.sec.lock() {
            g.challenges.clear();
            g.replay.clear();
            g.store.revoke_all_peers();
            return g.store.clone();
        }
        ConnectStore::load()
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Where Koda listens: the whole network, but trying things out stays inside this computer. Every
/// test build is a program Windows has not seen, and its firewall would ask about each one.
/// `KODA_LAN=1` opens it, to try with another device.
fn listens_on() -> Ipv4Addr {
    let trial = cfg!(test) || cfg!(debug_assertions) && std::env::var_os("KODA_HOME").is_some();
    if trial && std::env::var_os("KODA_LAN").is_none() { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED }
}

pub fn start_server(store: ConnectStore, port: u16, handler: AppRpcHandler, may_pair: PairGate) -> Result<ServerHandle, String> {
    let listener = TcpListener::bind((listens_on(), port))
        .map_err(|e| format!("No se pudo abrir el puerto {port}: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);

    let stop = Arc::new(AtomicBool::new(false));
    let sec = Arc::new(Mutex::new(ServerSecurity {
        store,
        challenges: HashMap::new(),
        failed_attempts: 0,
        locked_until: None,
        replay: HashMap::new(),
    }));

    // UDP discovery responder (replies only to explicit LAN probes, max ~65 replies/sec).
    let udp_stop = stop.clone();
    let udp_sec = sec.clone();
    std::thread::Builder::new()
        .name("koda-connect-udp".into())
        .spawn(move || run_discovery_responder(udp_stop, udp_sec, bound_port))
        .ok();

    HOSTING.store(true, Ordering::SeqCst);
    let tcp_stop = stop.clone();
    let tcp_sec = sec.clone();
    let active_conns = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new()
        .name("koda-connect-tcp".into())
        .spawn(move || {
            while !tcp_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, peer_addr)) => {
                        if tcp_stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if !is_private_lan_ip(peer_addr.ip()) {
                            continue;
                        }
                        if active_conns.load(Ordering::Relaxed) >= MAX_CONCURRENT_CONNS {
                            continue;
                        }
                        let guard_count = active_conns.clone();
                        guard_count.fetch_add(1, Ordering::Relaxed);
                        let conn_sec = tcp_sec.clone();
                        let conn_handler = handler.clone();
                        let conn_gate = may_pair.clone();
                        std::thread::spawn(move || {
                            let _ = handle_tcp_connection(stream, conn_sec, conn_handler, conn_gate);
                            guard_count.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(60));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(120)),
                }
            }
        })
        .map_err(|e| e.to_string())?;

    Ok(ServerHandle { stop, port: bound_port, sec })
}

fn run_discovery_responder(stop: Arc<AtomicBool>, sec: Arc<Mutex<ServerSecurity>>, tcp_port: u16) {
    let Ok(sock) = UdpSocket::bind((listens_on(), DISCOVERY_UDP_PORT)) else { return };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(300)));
    let mut buf = [0u8; 256];
    let mut last_reply = Instant::now() - Duration::from_secs(1);

    while !stop.load(Ordering::Relaxed) {
        let Ok((n, src)) = sock.recv_from(&mut buf) else { continue };
        if !is_private_lan_ip(src.ip()) {
            continue;
        }
        if &buf[..n] != DISCOVER_MAGIC {
            continue;
        }
        // Short: two devices searching at the same moment must both get an answer.
        if last_reply.elapsed() < Duration::from_millis(15) {
            continue;
        }
        last_reply = Instant::now();
        let (id, name) = match sec.lock() {
            Ok(g) => (g.store.host_id.clone(), g.store.host_name.clone()),
            Err(_) => continue,
        };
        let beacon = DiscoveryBeacon { koda: 1, id, name, port: tcp_port, lan: None, phone: PHONE };
        if let Ok(payload) = serde_json::to_vec(&beacon) {
            let _ = sock.send_to(&payload, src);
        }
    }
}

fn handle_tcp_connection(
    mut stream: TcpStream,
    sec: Arc<Mutex<ServerSecurity>>,
    handler: AppRpcHandler,
    may_pair: PairGate,
) -> Result<(), String> {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(12)));

    let (path, body) = read_http_request(&mut stream)?;
    match path.as_str() {
        "/v1/pair" => {
            if body.len() > MAX_PAIR_BODY {
                return write_http_json(&mut stream, 413, &PairResponse::Error { message: "Solicitud demasiado grande".into() });
            }
            let resp = if may_pair() {
                process_pair_request(&sec, &body)
            } else {
                PairResponse::Error { message: "Abre en ese teléfono Ajustes › Control remoto, donde se ve el PIN, y vuelve a intentarlo".into() }
            };
            write_http_json(&mut stream, 200, &resp)
        }
        // Who is here (what the UDP beacon says), for phones that reach us over USB, where UDP
        // discovery can't go.
        "/v1/hello" => {
            let (id, name) = match sec.lock() {
                Ok(g) => (g.store.host_id.clone(), g.store.host_name.clone()),
                Err(_) => return Err("estado bloqueado".into()),
            };
            let port = stream.local_addr().map(|a| a.port()).unwrap_or(DEFAULT_TCP_PORT);
            let lan = local_lan_ip().map(|ip| SocketAddr::new(IpAddr::V4(ip), port).to_string());
            write_http_json(&mut stream, 200, &DiscoveryBeacon { koda: 1, id, name, port, lan, phone: PHONE })
        }
        "/v1/rpc" => {
            let reply = process_rpc_request(&sec, &handler, &body);
            let status = if reply.ok { 200 } else { 401 };
            write_http_json(&mut stream, status, &reply)
        }
        _ => write_http_json(&mut stream, 404, &EncryptedReply {
            ok: false,
            nonce: String::new(),
            ciphertext: String::new(),
            error: "Ruta no encontrada".into(),
        }),
    }
}

fn process_pair_request(sec: &Arc<Mutex<ServerSecurity>>, body: &[u8]) -> PairResponse {
    let Ok(req) = serde_json::from_slice::<PairRequest>(body) else {
        return PairResponse::Error { message: "Solicitud de vinculación inválida".into() };
    };

    match req {
        PairRequest::Init { client_pk, client_nonce, device_name } => {
            let mut guard = match sec.lock() {
                Ok(g) => g,
                Err(_) => return PairResponse::Error { message: "Error interno".into() },
            };
            guard.challenges.retain(|_, ch| ch.created.elapsed() < CHALLENGE_TTL);
            if let Some(until) = guard.locked_until {
                if Instant::now() < until {
                    let secs = until.saturating_duration_since(Instant::now()).as_secs().max(1);
                    return PairResponse::Error {
                        message: format!("Demasiados intentos fallidos. Espera {secs} s y usa el PIN nuevo que verás allí."),
                    };
                }
                guard.locked_until = None;
                guard.failed_attempts = 0;
            }
            if guard.challenges.len() >= 16 {
                return PairResponse::Error { message: "Demasiadas vinculaciones pendientes".into() };
            }

            let Ok(cpk_vec) = B64.decode(client_pk.trim()) else {
                return PairResponse::Error { message: "Clave pública inválida".into() };
            };
            let Ok(cpk_arr): Result<[u8; 32], _> = cpk_vec.try_into() else {
                return PairResponse::Error { message: "Clave X25519 inválida".into() };
            };
            let Ok(cnonce_vec) = B64.decode(client_nonce.trim()) else {
                return PairResponse::Error { message: "Nonce inválido".into() };
            };
            let Ok(cnonce_arr): Result<[u8; 16], _> = cnonce_vec.try_into() else {
                return PairResponse::Error { message: "Nonce de tamaño inválido".into() };
            };

            let Ok(server_sk) = EphemeralPrivateKey::generate(&X25519, rng()) else {
                return PairResponse::Error { message: "Error criptográfico".into() };
            };
            let Ok(server_pk_ref) = server_sk.compute_public_key() else {
                return PairResponse::Error { message: "Error criptográfico".into() };
            };
            let mut spk_arr = [0u8; 32];
            spk_arr.copy_from_slice(server_pk_ref.as_ref());

            let peer_pub = UnparsedPublicKey::new(&X25519, cpk_arr);
            let Ok(ecdh_shared) = agreement::agree_ephemeral(server_sk, &peer_pub, |shared| {
                let mut out = [0u8; 32];
                out.copy_from_slice(shared);
                out
            }) else {
                return PairResponse::Error { message: "Intercambio ECDH rechazado".into() };
            };

            let mut server_salt = [0u8; 16];
            if fill_random(&mut server_salt).is_err() {
                return PairResponse::Error { message: "Error aleatorio".into() };
            }
            let challenge_id = random_hex(16);
            let clean_name = sanitize_str(&device_name, 48);
            guard.challenges.insert(
                challenge_id.clone(),
                PendingChallenge {
                    created: Instant::now(),
                    device_name: if clean_name.is_empty() { "Móvil Koda".into() } else { clean_name },
                    ecdh_shared,
                    client_pk: cpk_arr,
                    server_pk: spk_arr,
                    client_nonce: cnonce_arr,
                    server_salt,
                },
            );

            PairResponse::Challenge {
                challenge_id,
                server_pk: B64.encode(spk_arr),
                server_salt: B64.encode(server_salt),
            }
        }
        PairRequest::Confirm { challenge_id, client_proof } => {
            // Constant pacing on confirm to blunt timing probes.
            std::thread::sleep(Duration::from_millis(120));

            let mut guard = match sec.lock() {
                Ok(g) => g,
                Err(_) => return PairResponse::Error { message: "Error interno".into() },
            };
            let Some(ch) = guard.challenges.remove(challenge_id.trim()) else {
                return PairResponse::Error { message: "Sesión de vinculación expirada; intenta de nuevo".into() };
            };
            if ch.created.elapsed() >= CHALLENGE_TTL {
                return PairResponse::Error { message: "Sesión de vinculación expirada".into() };
            }

            let Ok(provided_proof) = B64.decode(client_proof.trim()) else {
                return PairResponse::Error { message: "Prueba inválida".into() };
            };
            let pin = guard.store.pin.clone();
            let Ok((client_proof_key, server_proof_key, wrap_key)) = derive_pairing_keys(
                &pin,
                &ch.ecdh_shared,
                &ch.client_pk,
                &ch.server_pk,
                &ch.client_nonce,
                &ch.server_salt,
            ) else {
                return PairResponse::Error { message: "Error derivando claves".into() };
            };

            if verify_proof_tag(&client_proof_key, b"KODA-CLIENT-PROOF-V1", &provided_proof).is_err() {
                guard.failed_attempts += 1;
                if guard.failed_attempts >= MAX_FAILED_PIN_ATTEMPTS {
                    guard.locked_until = Some(Instant::now() + LOCKOUT_DURATION);
                    guard.challenges.clear();
                    guard.store.rotate_pin();
                    return PairResponse::Error {
                        message: "5 intentos fallidos: vinculación bloqueada 5 min y allí verás un PIN nuevo.".into(),
                    };
                }
                return PairResponse::Error { message: "PIN incorrecto".into() };
            }

            guard.failed_attempts = 0;
            guard.locked_until = None;

            let device_id = random_hex(16);
            let mut device_key = [0u8; 32];
            if fill_random(&mut device_key).is_err() {
                return PairResponse::Error { message: "Error generando clave de sesión".into() };
            }
            let key_b64 = B64.encode(device_key);

            let creds = WrappedCredentials {
                device_id: device_id.clone(),
                device_key_b64: key_b64.clone(),
                host_id: guard.store.host_id.clone(),
                host_name: guard.store.host_name.clone(),
                phone: PHONE,
            };
            let Ok(creds_bytes) = serde_json::to_vec(&creds) else {
                return PairResponse::Error { message: "Error serializando credenciales".into() };
            };
            let aad = format!("KODA-WRAP-V1:{challenge_id}");
            let Ok((nonce, wrapped)) = aead_seal(&wrap_key, &aad, &creds_bytes) else {
                return PairResponse::Error { message: "Error cifrando credenciales".into() };
            };

            // Keep bounded peer list (max 16 devices; replace oldest if full).
            if guard.store.peers.len() >= 16 {
                guard.store.peers.remove(0);
            }
            guard.store.peers.push(PairedPeer {
                device_id,
                device_name: ch.device_name,
                key_b64,
                paired_at: now_unix(),
            });
            guard.store.save();

            let server_proof = compute_proof_tag(&server_proof_key, b"KODA-SERVER-PROOF-V1");
            PairResponse::Paired {
                server_proof: B64.encode(server_proof),
                nonce,
                wrapped,
            }
        }
    }
}

fn process_rpc_request(
    sec: &Arc<Mutex<ServerSecurity>>,
    handler: &AppRpcHandler,
    body: &[u8],
) -> EncryptedReply {
    let fail = |msg: &str| EncryptedReply {
        ok: false,
        nonce: String::new(),
        ciphertext: String::new(),
        error: msg.to_string(),
    };

    let Ok(env) = serde_json::from_slice::<EncryptedEnvelope>(body) else {
        return fail("Sobre cifrado inválido");
    };

    let peer_key = {
        let Ok(guard) = sec.lock() else { return fail("Error interno") };
        let Some(peer) = guard.store.peers.iter().find(|p| p.device_id == env.device_id) else {
            return fail("Dispositivo no vinculado o revocado");
        };
        match decode_key32(&peer.key_b64) {
            Ok(k) => k,
            Err(e) => return fail(&e),
        }
    };

    let req_aad = format!("KODA-RPC-REQ-V1:{}", env.device_id);
    let plain = match aead_open(&peer_key, &env.nonce, &req_aad, &env.ciphertext) {
        Ok(p) => p,
        Err(e) => return fail(&e),
    };

    let Ok(inner) = serde_json::from_slice::<InnerRequest>(&plain) else {
        return fail("Carga RPC inválida");
    };

    let now = now_unix();
    if now.abs_diff(inner.ts) > TIMESTAMP_SKEW_SECS {
        return fail("Marca de tiempo fuera de rango (verifica la hora de tus dispositivos)");
    }

    // Replay check under lock: 64-packet sliding window within `session_id` (RFC-6479 bitmap).
    if inner.seq == 0 {
        return fail("Secuencia inválida");
    }
    {
        let Ok(mut guard) = sec.lock() else { return fail("Error interno") };
        match guard.replay.get_mut(&env.device_id) {
            Some((last_session, max_seq, mask)) if *last_session == inner.session_id => {
                if inner.seq > *max_seq {
                    let shift = inner.seq - *max_seq;
                    *mask = if shift >= 64 { 1u64 } else { (*mask << shift) | 1u64 };
                    *max_seq = inner.seq;
                } else {
                    let diff = *max_seq - inner.seq;
                    if diff >= 64 || (*mask & (1u64 << diff)) != 0 {
                        return fail("Paquete repetido rechazado (anti-replay)");
                    }
                    *mask |= 1u64 << diff;
                }
            }
            _ => {
                guard.replay.insert(env.device_id.clone(), (inner.session_id, inner.seq, 1u64));
            }
        }
    }

    let op = match inner.op {
        RpcRequest::Sync(bundle) => RpcRequest::Sync(sanitize_bundle(bundle)),
        RpcRequest::Command(RemoteCmd::Volume(v)) => RpcRequest::Command(RemoteCmd::Volume(v.clamp(0.0, 200.0))),
        RpcRequest::Command(RemoteCmd::Seek(s)) => {
            if !s.is_finite() || s < 0.0 || s > 86_400.0 {
                return fail("Posición de búsqueda inválida");
            }
            RpcRequest::Command(RemoteCmd::Seek(s))
        }
        RpcRequest::Command(RemoteCmd::PlayTrack { yt_id, title, artist, album, duration, thumbnail }) => {
            let clean_yt = yt_id.filter(|id| is_valid_yt_id(id));
            RpcRequest::Command(RemoteCmd::PlayTrack {
                yt_id: clean_yt,
                title: sanitize_str(&title, MAX_STR_LEN),
                artist: sanitize_str(&artist, MAX_STR_LEN),
                album: sanitize_str(&album, MAX_STR_LEN),
                duration: if duration.is_finite() && (0.0..=86_400.0).contains(&duration) { duration } else { 0.0 },
                thumbnail: thumbnail.map(|u| sanitize_url(&u)).filter(|u| !u.is_empty()),
            })
        }
        RpcRequest::Command(RemoteCmd::PlayTracks { tracks, start, shuffled }) => {
            let clean: Vec<RemoteTrackSpec> = tracks
                .into_iter()
                .take(1024)
                .filter_map(RemoteTrackSpec::sanitized)
                .collect();
            let clamped_start = start.min(clean.len().saturating_sub(1));
            RpcRequest::Command(RemoteCmd::PlayTracks { tracks: clean, start: clamped_start, shuffled })
        }
        RpcRequest::Command(RemoteCmd::EnqueueTracks { mode, tracks }) => {
            let clean: Vec<RemoteTrackSpec> = tracks
                .into_iter()
                .take(1024)
                .filter_map(RemoteTrackSpec::sanitized)
                .collect();
            RpcRequest::Command(RemoteCmd::EnqueueTracks { mode, tracks: clean })
        }
        RpcRequest::Command(RemoteCmd::SetEffects { effects, rate }) => {
            let clean_rate = if rate.is_finite() { rate.clamp(0.25, 4.0) } else { 1.0 };
            RpcRequest::Command(RemoteCmd::SetEffects { effects: effects.clamped(), rate: clean_rate })
        }
        other => other,
    };

    let resp = handler(op);
    let Ok(resp_bytes) = serde_json::to_vec(&resp) else {
        return fail("Error serializando respuesta");
    };
    let resp_aad = format!("KODA-RPC-RESP-V1:{}", env.nonce);
    match aead_seal(&peer_key, &resp_aad, &resp_bytes) {
        Ok((nonce, ciphertext)) => EncryptedReply {
            ok: true,
            nonce,
            ciphertext,
            error: String::new(),
        },
        Err(e) => fail(&e),
    }
}

// ---------------------------------------------------------------------------------------------
// Client (Mobile -> Windows)
// ---------------------------------------------------------------------------------------------

static CLIENT_SESSION_ID: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
static CLIENT_SEQ: AtomicU64 = AtomicU64::new(0);

fn next_client_seq() -> (u64, u64) {
    let sid = *CLIENT_SESSION_ID.get_or_init(|| {
        let mut b = [0u8; 8];
        let _ = rng().fill(&mut b);
        u64::from_le_bytes(b).max(1)
    });
    let seq = CLIENT_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    (sid, seq)
}

pub fn normalize_addr(raw: &str) -> Result<SocketAddr, String> {
    let trimmed = raw.trim().trim_start_matches("http://").trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Escribe la dirección IP del otro equipo (ej. 192.168.1.50)".into());
    }
    let with_port = if trimmed.contains(':') {
        trimmed.to_string()
    } else {
        format!("{trimmed}:{DEFAULT_TCP_PORT}")
    };
    let addr: SocketAddr = with_port
        .parse()
        .map_err(|_| format!("Dirección IP inválida: «{trimmed}» (usa formato 192.168.x.x o 192.168.x.x:{DEFAULT_TCP_PORT})"))?;
    if !is_private_lan_ip(addr.ip()) {
        return Err("Por seguridad, Koda Connect solo permite direcciones de red local (LAN)".into());
    }
    Ok(addr)
}

/// Discovers Koda Windows hosts on the local Wi-Fi via UDP probe + unicast reply (`~650 ms`).
/// Everyone on this network willing to be controlled, but not this Koda itself (`own_id`).
pub fn discover_hosts(own_id: &str) -> Vec<DiscoveredHost> {
    // Bound to the wifi's own address when there is one: with a VPN on, a socket on "any address"
    // would send the question into the VPN.
    let lan = if listens_on().is_loopback() { Some(Ipv4Addr::LOCALHOST) } else { local_lan_ip() };
    let bound = lan.and_then(|ip| UdpSocket::bind((ip, 0)).ok());
    let Some(sock) = bound.or_else(|| UdpSocket::bind("0.0.0.0:0").ok()) else { return Vec::new() };
    let _ = sock.set_broadcast(true);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(220)));

    let mut targets = vec![SocketAddr::from(([255, 255, 255, 255], DISCOVERY_UDP_PORT))];
    if let Some(ip) = lan {
        let oct = ip.octets();
        targets.push(SocketAddr::from(([oct[0], oct[1], oct[2], 255], DISCOVERY_UDP_PORT)));
    }
    for t in &targets {
        let _ = sock.send_to(DISCOVER_MAGIC, t);
    }

    let mut found: Vec<DiscoveredHost> = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(650);
    let mut buf = [0u8; 1024];
    while Instant::now() < deadline {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                if !is_private_lan_ip(src.ip()) {
                    continue;
                }
                if let Ok(beacon) = serde_json::from_slice::<DiscoveryBeacon>(&buf[..n]) {
                    if beacon.koda == 1 && beacon.id != own_id && !found.iter().any(|h| h.host_id == beacon.id) {
                        found.push(DiscoveredHost {
                            host_id: sanitize_str(&beacon.id, 32),
                            host_name: sanitize_str(&beacon.name, 48),
                            addr: SocketAddr::new(src.ip(), beacon.port).to_string(),
                            phone: beacon.phone,
                        });
                    }
                }
            }
            Err(_) => {
                // Send one retry half-way through for lossy Wi-Fi.
                for t in &targets {
                    let _ = sock.send_to(DISCOVER_MAGIC, t);
                }
                if Instant::now() >= deadline {
                    break;
                }
            }
        }
    }
    if let Some(usb) = (!HOSTING.load(Ordering::SeqCst)).then(discover_usb_host).flatten() {
        if !found.iter().any(|h| h.host_id == usb.host_id) {
            found.push(usb);
        }
    }
    found
}

/// Performs mutual X25519 + PBKDF2-HMAC-SHA256 pairing with a Koda Windows host.
pub fn pair_with_host(addr_raw: &str, pin: &str, device_name: &str) -> Result<SavedTarget, String> {
    let addr = normalize_addr(addr_raw)?;
    let clean_pin = pin.trim();
    if clean_pin.len() != 6 || !clean_pin.chars().all(|c| c.is_ascii_digit()) {
        return Err("El PIN debe tener exactamente 6 dígitos".into());
    }

    let client_sk = EphemeralPrivateKey::generate(&X25519, rng()).map_err(|_| "Error generando clave X25519")?;
    let client_pk_ref = client_sk.compute_public_key().map_err(|_| "Error calculando clave pública")?;
    let mut client_pk = [0u8; 32];
    client_pk.copy_from_slice(client_pk_ref.as_ref());

    let mut client_nonce = [0u8; 16];
    fill_random(&mut client_nonce)?;

    let init_req = PairRequest::Init {
        client_pk: B64.encode(client_pk),
        client_nonce: B64.encode(client_nonce),
        device_name: sanitize_str(device_name, 48),
    };
    let init_resp: PairResponse = http_post_json(addr, true, "/v1/pair", &init_req, Duration::from_secs(6))?;
    let (challenge_id, server_pk_b64, server_salt_b64) = match init_resp {
        PairResponse::Challenge { challenge_id, server_pk, server_salt } => (challenge_id, server_pk, server_salt),
        PairResponse::Error { message } => return Err(message),
        PairResponse::Paired { .. } => return Err("Respuesta inesperada del servidor".into()),
    };

    let spk_vec = B64.decode(server_pk_b64.trim()).map_err(|_| "Clave del servidor inválida")?;
    let server_pk: [u8; 32] = spk_vec.try_into().map_err(|_| "Longitud X25519 inválida")?;
    let ssalt_vec = B64.decode(server_salt_b64.trim()).map_err(|_| "Salt del servidor inválido")?;
    let server_salt: [u8; 16] = ssalt_vec.try_into().map_err(|_| "Longitud de salt inválida")?;

    let peer_pub = UnparsedPublicKey::new(&X25519, server_pk);
    let ecdh_shared = agreement::agree_ephemeral(client_sk, &peer_pub, |shared| {
        let mut out = [0u8; 32];
        out.copy_from_slice(shared);
        out
    })
    .map_err(|_| "Intercambio X25519 rechazado")?;

    let (client_proof_key, server_proof_key, wrap_key) = derive_pairing_keys(
        clean_pin,
        &ecdh_shared,
        &client_pk,
        &server_pk,
        &client_nonce,
        &server_salt,
    )?;

    let client_proof = compute_proof_tag(&client_proof_key, b"KODA-CLIENT-PROOF-V1");
    let confirm_req = PairRequest::Confirm {
        challenge_id: challenge_id.clone(),
        client_proof: B64.encode(client_proof),
    };
    let confirm_resp: PairResponse = http_post_json(addr, true, "/v1/pair", &confirm_req, Duration::from_secs(8))?;
    match confirm_resp {
        PairResponse::Paired { server_proof, nonce, wrapped } => {
            let srv_proof = B64.decode(server_proof.trim()).map_err(|_| "Prueba del servidor inválida")?;
            verify_proof_tag(&server_proof_key, b"KODA-SERVER-PROOF-V1", &srv_proof)
                .map_err(|_| "Autenticación mutua falló: el servidor no demostró conocer el PIN")?;

            let aad = format!("KODA-WRAP-V1:{challenge_id}");
            let plain = aead_open(&wrap_key, &nonce, &aad, &wrapped)?;
            let creds: WrappedCredentials =
                serde_json::from_slice(&plain).map_err(|_| "Credenciales recibidas corruptas")?;

            Ok(SavedTarget {
                host_id: sanitize_str(&creds.host_id, 32),
                host_name: sanitize_str(&creds.host_name, 48),
                addr: addr.to_string(),
                device_id: creds.device_id,
                key_b64: creds.device_key_b64,
                phone: creds.phone,
            })
        }
        PairResponse::Error { message } => Err(message),
        PairResponse::Challenge { .. } => Err("Respuesta inesperada en confirmación".into()),
    }
}

/// Sends an AEAD-encrypted RPC request to a paired Koda Windows host and verifies the encrypted reply.
pub fn send_rpc(target: &SavedTarget, op: RpcRequest, timeout: Duration) -> Result<RpcResponse, String> {
    let addr = normalize_addr(&target.addr)?;
    let key = decode_key32(&target.key_b64)?;
    let (session_id, seq) = next_client_seq();
    let op = match op {
        RpcRequest::Sync(bundle) => RpcRequest::Sync(sanitize_bundle(bundle)),
        other => other,
    };
    let inner = InnerRequest { ts: now_unix(), session_id, seq, op };
    let plain = serde_json::to_vec(&inner).map_err(|e| e.to_string())?;
    let req_aad = format!("KODA-RPC-REQ-V1:{}", target.device_id);
    let (nonce, ciphertext) = aead_seal(&key, &req_aad, &plain)?;

    let env = EncryptedEnvelope {
        device_id: target.device_id.clone(),
        nonce: nonce.clone(),
        ciphertext,
    };
    let reply: EncryptedReply = http_post_json(addr, !target.phone, "/v1/rpc", &env, timeout)?;
    if !reply.ok {
        return Err(if reply.error.is_empty() { "El otro equipo rechazó la solicitud".into() } else { reply.error });
    }
    let resp_aad = format!("KODA-RPC-RESP-V1:{nonce}");
    let resp_plain = aead_open(&key, &reply.nonce, &resp_aad, &reply.ciphertext)?;
    let parsed: RpcResponse = serde_json::from_slice(&resp_plain).map_err(|_| "Respuesta RPC inválida")?;
    match parsed {
        RpcResponse::Error(msg) => Err(msg),
        ok => Ok(ok),
    }
}

type RpcDone = Box<dyn FnOnce(Result<RpcResponse, String>) + Send + 'static>;

#[derive(Default)]
struct CoalescedClientQueue {
    discrete: std::collections::VecDeque<(SavedTarget, RpcRequest, Duration, RpcDone)>,
    latest_volume: Option<(SavedTarget, f32, Duration, RpcDone)>,
    latest_seek: Option<(SavedTarget, f64, Duration, RpcDone)>,
    latest_effects: Option<(SavedTarget, crate::vlc::Effects, f32, Duration, RpcDone)>,
    latest_poll: Option<(SavedTarget, Duration, RpcDone)>,
}

impl CoalescedClientQueue {
    fn pop_next(&mut self) -> Option<(SavedTarget, RpcRequest, Duration, RpcDone)> {
        if let Some(item) = self.discrete.pop_front() {
            return Some(item);
        }
        if let Some((t, v, d, cb)) = self.latest_volume.take() {
            return Some((t, RpcRequest::Command(RemoteCmd::Volume(v)), d, cb));
        }
        if let Some((t, s, d, cb)) = self.latest_seek.take() {
            return Some((t, RpcRequest::Command(RemoteCmd::Seek(s)), d, cb));
        }
        if let Some((t, fx, r, d, cb)) = self.latest_effects.take() {
            return Some((
                t,
                RpcRequest::Command(RemoteCmd::SetEffects { effects: fx, rate: r }),
                d,
                cb,
            ));
        }
        if let Some((t, d, cb)) = self.latest_poll.take() {
            return Some((t, RpcRequest::GetState, d, cb));
        }
        None
    }
}

struct ClientRpcWorker {
    queue: Mutex<CoalescedClientQueue>,
    cv: std::sync::Condvar,
}

static CLIENT_WORKER: std::sync::OnceLock<Arc<ClientRpcWorker>> = std::sync::OnceLock::new();

fn client_worker() -> &'static Arc<ClientRpcWorker> {
    CLIENT_WORKER.get_or_init(|| {
        let worker = Arc::new(ClientRpcWorker {
            queue: Mutex::new(CoalescedClientQueue::default()),
            cv: std::sync::Condvar::new(),
        });
        let w = worker.clone();
        let _ = std::thread::Builder::new()
            .name("koda-connect-client".into())
            .spawn(move || loop {
                let job = {
                    let Ok(mut g) = w.queue.lock() else { break };
                    loop {
                        if let Some(next) = g.pop_next() {
                            break next;
                        }
                        match w.cv.wait(g) {
                            Ok(waited) => g = waited,
                            Err(_) => return,
                        }
                    }
                };
                let (target, op, timeout, done) = job;
                let res = send_rpc(&target, op, timeout);
                done(res);
            });
        worker
    })
}

/// Enqueues an encrypted client RPC on Koda's single serialized LAN worker, coalescing rapid
/// hardware volume repeats, slider drags (`Volume`, `Seek`, `SetEffects`), and `GetState` polls
/// so wire `CLIENT_SEQ` stays strictly ordered and connection slots are never exhausted.
pub fn enqueue_rpc(
    target: SavedTarget,
    op: RpcRequest,
    timeout: Duration,
    done: impl FnOnce(Result<RpcResponse, String>) + Send + 'static,
) {
    let w = client_worker();
    if let Ok(mut g) = w.queue.lock() {
        let boxed: RpcDone = Box::new(done);
        match op {
            RpcRequest::GetState => {
                g.latest_poll = Some((target, timeout, boxed));
            }
            RpcRequest::Command(RemoteCmd::Volume(v)) => {
                g.latest_volume = Some((target, v, timeout, boxed));
            }
            RpcRequest::Command(RemoteCmd::Seek(s)) => {
                g.latest_seek = Some((target, s, timeout, boxed));
            }
            RpcRequest::Command(RemoteCmd::SetEffects { effects, rate }) => {
                g.latest_effects = Some((target, effects, rate, timeout, boxed));
            }
            other => {
                if g.discrete.len() < 64 {
                    g.discrete.push_back((target, other, timeout, boxed));
                }
            }
        }
        w.cv.notify_one();
    }
}

// ---------------------------------------------------------------------------------------------
// Minimal hardened HTTP/1.1 framing over raw TcpStream (zero browser/CORS surface)
// ---------------------------------------------------------------------------------------------

/// The phone's end of the USB tunnel: Koda on the PC runs `adb reverse` for each plugged-in phone
/// (see `usb_bridge`), so this loopback port reaches the PC with no network at all.
fn usb_route(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// The route that answered last: USB first while it is the one that works (a VPN blocking the LAN
/// would otherwise cost every request a failed connection attempt first).
static PREFER_USB: AtomicBool = AtomicBool::new(false);

/// Connects to the PC at `addr`, or through the USB tunnel when the network can't reach it.
/// `cable`: whether a USB cable could lead there too.
fn connect_routed(addr: SocketAddr, cable: bool) -> Result<TcpStream, String> {
    let usb = (cable && !addr.ip().is_loopback() && !HOSTING.load(Ordering::SeqCst)).then(|| usb_route(addr.port()));
    let routes: Vec<SocketAddr> = match usb {
        Some(u) if PREFER_USB.load(Ordering::Relaxed) => vec![u, addr],
        Some(u) => vec![addr, u],
        None => vec![addr],
    };
    for route in routes {
        // Over USB the answer is instant (connected or refused); the LAN gets the usual wait.
        let wait = if route.ip().is_loopback() { Duration::from_millis(700) } else { Duration::from_millis(2500) };
        if let Ok(stream) = TcpStream::connect_timeout(&route, wait) {
            if usb.is_some() {
                PREFER_USB.store(route.ip().is_loopback(), Ordering::Relaxed);
            }
            return Ok(stream);
        }
    }
    Err(format!(
        "No se pudo conectar con {addr}. Comprueba que Koda esté abierto allí con el control remoto activado, y en la misma red Wi-Fi"
    ))
}

/// A Koda PC reachable over USB right now (see `usb_route`), if any.
fn discover_usb_host() -> Option<DiscoveredHost> {
    let beacon: DiscoveryBeacon =
        http_post_json(usb_route(DEFAULT_TCP_PORT), true, "/v1/hello", &serde_json::json!({}), Duration::from_secs(2)).ok()?;
    (beacon.koda == 1).then(|| DiscoveredHost {
        host_id: sanitize_str(&beacon.id, 32),
        host_name: format!("{} (USB)", sanitize_str(&beacon.name, 48)),
        // Its LAN address when it has one: requests try it and fall back to USB by themselves.
        addr: beacon
            .lan
            .and_then(|a| normalize_addr(&a).ok())
            .map(|a| a.to_string())
            .unwrap_or_else(|| usb_route(DEFAULT_TCP_PORT).to_string()),
        phone: false,
    })
}

fn http_post_json<Req: Serialize, Resp: for<'de> Deserialize<'de>>(
    addr: SocketAddr,
    cable: bool,
    path: &str,
    payload: &Req,
    timeout: Duration,
) -> Result<Resp, String> {
    let body = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    let mut stream = connect_routed(addr, cable)?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(timeout));
    let _ = stream.set_read_timeout(Some(timeout));

    let header = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nX-Koda-Connect: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).and_then(|_| stream.write_all(&body)).map_err(|e| format!("Error de envío: {e}"))?;

    let resp_body = read_http_response(&mut stream)?;
    serde_json::from_slice(&resp_body).map_err(|_| "Respuesta inválida del servidor Koda".into())
}

fn read_http_request(stream: &mut TcpStream) -> Result<(String, Vec<u8>), String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut hdr_buf = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    while hdr_buf.len() < 8192 {
        if Instant::now() >= deadline {
            return Err("Tiempo de espera HTTP agotado".into());
        }
        let n = stream.read(&mut byte).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hdr_buf.push(byte[0]);
        if hdr_buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    if !hdr_buf.ends_with(b"\r\n\r\n") {
        return Err("Cabecera HTTP incompleta o excesiva".into());
    }

    let hdr_str = std::str::from_utf8(&hdr_buf).map_err(|_| "Cabecera no UTF-8")?;
    let mut lines = hdr_str.split("\r\n");
    let req_line = lines.next().ok_or("Solicitud vacía")?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    if method != "POST" {
        return Err("Método no permitido".into());
    }

    let mut content_length: Option<usize> = None;
    let mut has_protocol_hdr = false;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some((name, val)) = line.split_once(':') else { continue };
        let key = name.trim().to_ascii_lowercase();
        let val = val.trim();
        // Block all browser cross-origin / DNS-rebinding / Fetch requests immediately.
        if key == "origin" || key == "referer" || key.starts_with("sec-fetch-") {
            return Err("Solicitudes desde navegadores bloqueadas por seguridad".into());
        }
        if key == HEADER_PROTOCOL && val == "1" {
            has_protocol_hdr = true;
        }
        if key == "content-length" {
            content_length = val.parse::<usize>().ok();
        }
    }
    if !has_protocol_hdr {
        return Err("Falta cabecera de protocolo Koda Connect".into());
    }
    let len = content_length.ok_or("Falta Content-Length")?;
    if len > MAX_RPC_BODY {
        return Err("Cuerpo excede el límite máximo permitido".into());
    }

    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
        return Err("Tiempo de espera HTTP agotado".into());
    }
    let _ = stream.set_read_timeout(Some(rem));
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body).map_err(|e| format!("Cuerpo incompleto: {e}"))?;
    Ok((path.to_string(), body))
}

fn read_http_response(stream: &mut TcpStream) -> Result<Vec<u8>, String> {
    let mut hdr_buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    while hdr_buf.len() < 8192 {
        let n = stream.read(&mut byte).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hdr_buf.push(byte[0]);
        if hdr_buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let hdr_str = std::str::from_utf8(&hdr_buf).map_err(|_| "Respuesta HTTP inválida")?;
    let mut content_length: Option<usize> = None;
    for line in hdr_str.split("\r\n").skip(1) {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                content_length = val.trim().parse::<usize>().ok();
            }
        }
    }
    let max_len = content_length.unwrap_or(MAX_RPC_BODY).min(MAX_RPC_BODY);
    let mut body = Vec::with_capacity(max_len.min(65536));
    stream.take(max_len as u64).read_to_end(&mut body).map_err(|e| e.to_string())?;
    Ok(body)
}

fn write_http_json<T: Serialize>(stream: &mut TcpStream, status: u16, payload: &T) -> Result<(), String> {
    let body = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).and_then(|_| stream.write_all(&body)).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// Security & protocol unit tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_ip_filter_blocks_public_internet() {
        assert!(is_private_lan_ip("127.0.0.1".parse().unwrap()));
        assert!(is_private_lan_ip("192.168.1.44".parse().unwrap()));
        assert!(is_private_lan_ip("10.0.0.8".parse().unwrap()));
        assert!(is_private_lan_ip("172.16.5.2".parse().unwrap()));
        assert!(is_private_lan_ip("100.80.1.2".parse().unwrap()));
        assert!(!is_private_lan_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_private_lan_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_private_lan_ip("172.32.0.1".parse().unwrap()));
    }

    #[test]
    fn bundle_sanitizer_strips_local_paths_and_unc_shares() {
        let dirty = SyncBundle {
            playlists: vec![Playlist {
                unavailable: Vec::new(),
                pinned: None,
                renamed: false,
                id: 1,
                origin: None,
                shared: None,
                community: None,
                brought: None,
                name: "Mix\u{0007}".into(),
                items: vec![
                    Item::Local {
                        path: PathBuf::from(r"\\attacker.evil\smb\steal_ntlm.mp3"),
                        title: "100DRUM".into(),
                        artist: "Amaarae".into(),
                        album: "BLACK STAR".into(),
                        duration: 224.0,
                        art_key: "k".into(),
                    },
                    Item::YouTube {
                        id: "../../etc/passwd".into(),
                        title: "Bad".into(),
                        artist: "X".into(),
                        album: String::new(),
                        duration: 100.0,
                        thumbnail: Some("http://insecure.example/a.jpg".into()),
                    },
                    Item::YouTube {
                        id: "JseJETvMtHY".into(),
                        title: "BAILE INoLVIDABLE".into(),
                        artist: "Bad Bunny".into(),
                        album: "DtMF".into(),
                        duration: 360.0,
                        thumbnail: Some("https://i.ytimg.com/vi/JseJETvMtHY/hqdefault.jpg".into()),
                    },
                ],
            }],
            followed: vec![],
            listens: vec![],
        };
        let clean = sanitize_bundle(dirty);
        assert_eq!(clean.playlists[0].name, "Mix");
        assert_eq!(clean.playlists[0].items.len(), 2, "invalid YouTube ID dropped");
        match &clean.playlists[0].items[0] {
            Item::Local { path, title, .. } => {
                assert!(path.as_os_str().is_empty(), "UNC/filesystem path must be stripped");
                assert_eq!(title, "100DRUM");
            }
            _ => panic!("expected local item"),
        }
    }

    #[test]
    fn pairing_aead_rpc_tamper_and_lockout_end_to_end() {
        let mut store = ConnectStore::default();
        store.pin = "654321".into();
        store.host_name = "TestPC".into();

        let server = start_server(
            store,
            0,
            Arc::new(|op| match op {
                RpcRequest::GetState => RpcResponse::State(RemoteState {
                    host_name: "TestPC".into(),
                    title: "Clocks".into(),
                    artist: "Coldplay".into(),
                    playing: true,
                    volume: 85.0,
                    ..Default::default()
                }),
                RpcRequest::Command(_) => RpcResponse::Ack(RemoteState::default()),
                RpcRequest::Sync(b) => RpcResponse::Synced {
                    bundle: b,
                    summary: SyncCounts { playlists: 1, favorites: 2, artists: 1, listens: 3 },
                },
                // A real cover is ~60-100 KB: it must fit the encrypted channel's limits.
                RpcRequest::GetCover => RpcResponse::Cover { key: "k".into(), jpeg_b64: "A".repeat(140_000) },
                RpcRequest::GetQueueCover(key) => RpcResponse::Cover { key, jpeg_b64: "B".repeat(40_000) },
                RpcRequest::Friends { .. } => RpcResponse::FriendsWait,
            }),
            Arc::new(|| true),
        )
        .expect("bind ephemeral port");

        let addr = format!("127.0.0.1:{}", server.port());

        // Wrong PIN rejected.
        assert!(pair_with_host(&addr, "000000", "Mi Android").is_err());

        // Correct PIN completes mutual X25519 + PBKDF2 handshake.
        let target = pair_with_host(&addr, "654321", "Mi Android").expect("pair succeeds");
        assert_eq!(target.host_name, "TestPC");

        // Encrypted GetState succeeds.
        match send_rpc(&target, RpcRequest::GetState, Duration::from_secs(3)).expect("rpc ok") {
            RpcResponse::State(st) => {
                assert_eq!(st.title, "Clocks");
                assert!(st.playing);
            }
            other => panic!("unexpected response: {other:?}"),
        }

        // A PC-local cover (the remote control has no URL for it) comes back whole.
        match send_rpc(&target, RpcRequest::GetCover, Duration::from_secs(3)).expect("cover rpc ok") {
            RpcResponse::Cover { key, jpeg_b64 } => {
                assert_eq!(key, "k");
                assert_eq!(jpeg_b64.len(), 140_000);
            }
            other => panic!("unexpected response: {other:?}"),
        }

        // Tampered key is cryptographically rejected.
        let mut forged = target.clone();
        forged.key_b64 = B64.encode([7u8; 32]);
        assert!(send_rpc(&forged, RpcRequest::GetState, Duration::from_secs(3)).is_err());

        // 5 wrong PIN attempts trigger lockout + automatic PIN rotation.
        let old_pin = server.snapshot_store().pin;
        for _ in 0..5 {
            let _ = pair_with_host(&addr, "111111", "Attacker");
        }
        let new_pin = server.snapshot_store().pin;
        assert_ne!(old_pin, new_pin, "PIN must rotate on brute-force lockout");
        let locked_err = pair_with_host(&addr, &new_pin, "LegitDuringLockout").unwrap_err();
        assert!(locked_err.contains("bloqueada") || locked_err.contains("Demasiados intentos"));

        assert!(store_path().starts_with(std::env::temp_dir()), "tests must not write the real connect.json");
        let _ = std::fs::remove_file(store_path());
    }

    #[test]
    fn remote_effects_and_queue_rpc_round_trip_and_sanitization() {
        let mut store = ConnectStore::default();
        store.pin = "246810".into();
        store.host_name = "StudioPC".into();

        let state_cell: Arc<Mutex<RemoteState>> = Arc::new(Mutex::new(RemoteState {
            host_name: "StudioPC".into(),
            volume: 80.0,
            rate: 1.0,
            effects: Some(crate::vlc::Effects::default()),
            queue: Vec::new(),
            ..Default::default()
        }));
        let handler_state = state_cell.clone();

        let server = start_server(
            store,
            0,
            Arc::new(move |op| {
                let mut st = handler_state.lock().unwrap();
                match op {
                    RpcRequest::Friends { .. } => RpcResponse::FriendsWait,
                    RpcRequest::GetState => RpcResponse::State(st.clone()),
                    RpcRequest::Command(cmd) => {
                        match cmd {
                            RemoteCmd::Volume(v) => st.volume = v,
                            RemoteCmd::SetEffects { effects, rate } => {
                                st.effects = Some(effects);
                                st.rate = rate;
                            }
                            RemoteCmd::PlayTracks { tracks, start, shuffled } => {
                                st.shuffle = shuffled;
                                st.queue = tracks
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, t)| RemoteQueueEntry {
                                        title: t.title,
                                        artist: t.artist,
                                        album: t.album,
                                        duration: t.duration,
                                        playing: i == start,
                                        yt_id: t.yt_id,
                                        cover_url: t.thumbnail,
                                    cover_key: None,
                                    })
                                    .collect();
                            }
                            RemoteCmd::EnqueueTracks { mode, tracks } => {
                                let entries: Vec<RemoteQueueEntry> = tracks
                                    .into_iter()
                                    .map(|t| RemoteQueueEntry {
                                        title: t.title,
                                        artist: t.artist,
                                        album: t.album,
                                        duration: t.duration,
                                        playing: false,
                                        yt_id: t.yt_id,
                                        cover_url: t.thumbnail,
                                    cover_key: None,
                                    })
                                    .collect();
                                match mode {
                                    EnqueueMode::PlayNext => {
                                        let pos = st.queue.iter().position(|e| e.playing).map_or(st.queue.len(), |i| i + 1);
                                        for (offset, e) in entries.into_iter().enumerate() {
                                            st.queue.insert(pos + offset, e);
                                        }
                                    }
                                    EnqueueMode::AddToQueue => st.queue.extend(entries),
                                }
                            }
                            RemoteCmd::QueueMove { from, to } => {
                                if from < st.queue.len() && to < st.queue.len() {
                                    let item = st.queue.remove(from);
                                    st.queue.insert(to, item);
                                }
                            }
                            RemoteCmd::QueueRemove(idx) => {
                                if idx < st.queue.len() {
                                    st.queue.remove(idx);
                                }
                            }
                            RemoteCmd::QueueClear => {
                                st.queue.retain(|e| e.playing);
                            }
                            _ => {}
                        }
                        RpcResponse::Ack(st.clone())
                    }
                    RpcRequest::Sync(b) => RpcResponse::Synced { bundle: b, summary: SyncCounts::default() },
                    RpcRequest::GetCover | RpcRequest::GetQueueCover(_) => RpcResponse::Error("sin carátula".into()),
                }
            }),
            Arc::new(|| true),
        )
        .expect("bind ephemeral port");

        let addr = format!("127.0.0.1:{}", server.port());
        let target = pair_with_host(&addr, "246810", "Redmi 15 4G").expect("pair ok");

        // 1. PlayTracks sanitizes bad YouTube IDs / HTTP URLs and populates remote queue.
        let play_resp = send_rpc(
            &target,
            RpcRequest::Command(RemoteCmd::PlayTracks {
                tracks: vec![
                    RemoteTrackSpec {
                        yt_id: Some("JseJETvMtHY".into()),
                        title: "Disguise\u{0007}".into(),
                        artist: "Amaarae".into(),
                        album: "Fountain Baby".into(),
                        duration: 170.0,
                        thumbnail: Some("https://i.ytimg.com/vi/JseJETvMtHY/hqdefault.jpg".into()),
                    },
                    RemoteTrackSpec {
                        yt_id: Some("../evil".into()),
                        title: "Disguise (Remix) (feat. 6LACK)".into(),
                        artist: "Amaarae".into(),
                        album: "roses are red".into(),
                        duration: 171.0,
                        thumbnail: Some("http://plaintext.bad/cover.jpg".into()),
                    },
                ],
                start: 1,
                shuffled: false,
            }),
            Duration::from_secs(3),
        )
        .expect("PlayTracks ok");
        let RpcResponse::Ack(st) = play_resp else { panic!("expected Ack") };
        assert_eq!(st.queue.len(), 2);
        assert_eq!(st.queue[0].title, "Disguise");
        assert!(st.queue[1].playing);
        assert_eq!(st.queue[1].yt_id, None, "invalid yt_id must be stripped");
        assert_eq!(st.queue[1].cover_url, None, "non-HTTPS thumbnail must be stripped");

        // 2. EnqueueTracks + QueueMove + QueueClear round-trip.
        send_rpc(
            &target,
            RpcRequest::Command(RemoteCmd::EnqueueTracks {
                mode: EnqueueMode::PlayNext,
                tracks: vec![RemoteTrackSpec {
                    yt_id: None,
                    title: "Next Up".into(),
                    artist: "Koda".into(),
                    album: String::new(),
                    duration: 200.0,
                    thumbnail: None,
                }],
            }),
            Duration::from_secs(3),
        )
        .expect("EnqueueTracks ok");

        let RpcResponse::Ack(st_moved) = send_rpc(
            &target,
            RpcRequest::Command(RemoteCmd::QueueMove { from: 2, to: 0 }),
            Duration::from_secs(3),
        )
        .expect("QueueMove ok") else {
            panic!("expected Ack");
        };
        assert_eq!(st_moved.queue[0].title, "Next Up");

        // 3. SetEffects clamps out-of-range values and preserves Semitones, AutoEq, Studio PEQ.
        let mut fx = crate::vlc::Effects::default();
        fx.eq_enabled = true;
        fx.autoeq_index = 4;
        fx.studio_mode = true;
        fx.pitch_enabled = true;
        fx.pitch = 25.0; // must clamp to +12.0 st
        fx.bass_enabled = true;
        fx.bass = 75.0;
        fx.agc_enabled = true;
        let RpcResponse::Ack(st_fx) = send_rpc(
            &target,
            RpcRequest::Command(RemoteCmd::SetEffects { effects: fx, rate: 9.0 }),
            Duration::from_secs(3),
        )
        .expect("SetEffects ok") else {
            panic!("expected Ack");
        };
        let got_fx = st_fx.effects.expect("effects present");
        assert!(got_fx.eq_enabled && got_fx.studio_mode && got_fx.pitch_enabled && got_fx.bass_enabled && got_fx.agc_enabled);
        assert_eq!(got_fx.autoeq_index, 4);
        assert!((got_fx.pitch - 12.0).abs() < 1e-4, "semitones must clamp to 12.0");
        assert!((st_fx.rate - 4.0).abs() < 1e-4, "rate must clamp to 4.0");

        let RpcResponse::Ack(st_cleared) = send_rpc(
            &target,
            RpcRequest::Command(RemoteCmd::QueueClear),
            Duration::from_secs(3),
        )
        .expect("QueueClear ok") else {
            panic!("expected Ack");
        };
        assert_eq!(st_cleared.queue.len(), 1, "QueueClear keeps currently playing track");
        assert!(st_cleared.queue[0].playing);

        // 4. Rapid concurrent volume burst via `enqueue_rpc` coalesces cleanly without anti-replay rejections.
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        for step in 1..=20 {
            let tx_step = if step == 20 { Some(done_tx.clone()) } else { None };
            enqueue_rpc(
                target.clone(),
                RpcRequest::Command(RemoteCmd::Volume(50.0 + step as f32 * 5.0)),
                Duration::from_secs(3),
                move |res| {
                    if let Some(tx) = tx_step {
                        let _ = tx.send(res);
                    }
                },
            );
        }
        let burst_res = done_rx.recv_timeout(Duration::from_secs(5)).expect("coalesced RPC finishes");
        let RpcResponse::Ack(st_vol) = burst_res.expect("burst Ack ok") else {
            panic!("expected Ack");
        };
        assert!((st_vol.volume - 150.0).abs() < 1e-3, "final coalesced volume must reach 150%");

        let _ = std::fs::remove_file(store_path());
    }

    #[test]
    fn a_closed_pin_screen_pairs_nobody() {
        let store = ConnectStore { pin: "654321".into(), ..Default::default() };
        let open = Arc::new(AtomicBool::new(false));
        let gate = open.clone();
        let server = start_server(
            store,
            0,
            Arc::new(|_| RpcResponse::State(RemoteState::default())),
            Arc::new(move || gate.load(Ordering::SeqCst)),
        )
        .unwrap();
        let addr = format!("127.0.0.1:{}", server.port());
        assert!(pair_with_host(&addr, "654321", "Otro teléfono").unwrap_err().contains("Control remoto"));
        open.store(true, Ordering::SeqCst);
        let target = pair_with_host(&addr, "654321", "Otro teléfono").unwrap();
        // Those already paired go on with the screen closed.
        open.store(false, Ordering::SeqCst);
        assert!(send_rpc(&target, RpcRequest::GetState, Duration::from_secs(3)).is_ok());
    }

    /// A real phone that lets itself be controlled, on this network. Its PIN screen must be open:
    /// `KODA_PIN=… cargo test --lib drives_a_phone -- --ignored --nocapture`. `KODA_WATCH` = how many
    /// seconds to go on asking afterwards (turn its screen off meanwhile).
    #[test]
    #[ignore]
    fn drives_a_phone() {
        let found = discover_hosts("");
        for host in &found {
            println!("found: phone={} {}", host.phone, host.addr);
        }
        let addr = std::env::var("KODA_ADDR").ok().or_else(|| found.iter().find(|h| h.phone).map(|h| h.addr.clone())).expect("no phone found");
        let target = pair_with_host(&addr, &std::env::var("KODA_PIN").unwrap(), "Prueba").unwrap();
        assert!(target.phone);
        let ask = |request| {
            let started = Instant::now();
            let reply = send_rpc(&target, request, Duration::from_secs(5));
            (reply, started.elapsed().as_millis())
        };
        let state = |reply| match reply {
            Ok(RpcResponse::State(s) | RpcResponse::Ack(s)) => s,
            other => panic!("{other:?}"),
        };
        let before = state(ask(RpcRequest::GetState).0);
        println!("playing={} volume={}", before.playing, before.volume);
        for cmd in [RemoteCmd::Volume(20.0), RemoteCmd::Play, RemoteCmd::Pause, RemoteCmd::Next, RemoteCmd::Pause] {
            let name = format!("{cmd:?}");
            let (reply, ms) = ask(RpcRequest::Command(cmd));
            state(reply);
            std::thread::sleep(Duration::from_millis(1500));
            let now = state(ask(RpcRequest::GetState).0);
            println!("{name} ({ms} ms): playing={} position={:.1} volume={} song={}", now.playing, now.position, now.volume, !now.title.is_empty());
        }
        let watch = std::env::var("KODA_WATCH").ok().and_then(|s| s.parse().ok()).unwrap_or(0u64);
        let started = Instant::now();
        let (mut slowest, mut lost) = (0, 0);
        while started.elapsed().as_secs() < watch {
            let (reply, ms) = ask(RpcRequest::GetState);
            lost += u32::from(reply.is_err());
            slowest = slowest.max(ms);
            std::thread::sleep(Duration::from_secs(2));
        }
        println!("watched {watch} s: slowest {slowest} ms, lost {lost}");
        let _ = ask(RpcRequest::Command(RemoteCmd::Volume(before.volume)));
    }

    /// Pairs four devices with `addr` and has them all ask and give orders at once, as four phones
    /// controlling the same one would. Returns the slowest answer (ms).
    fn four_at_once(addr: &str, pin: &str) -> u128 {
        let targets: Vec<SavedTarget> = (1..=4).map(|n| pair_with_host(addr, pin, &format!("Prueba {n}")).unwrap()).collect();
        let threads: Vec<_> = targets
            .into_iter()
            .map(|target| {
                std::thread::spawn(move || {
                    let mut slowest = 0;
                    for turn in 0..12 {
                        let request = if turn % 4 == 3 { RpcRequest::Command(RemoteCmd::Pause) } else { RpcRequest::GetState };
                        let started = Instant::now();
                        send_rpc(&target, request, Duration::from_secs(5)).unwrap();
                        slowest = slowest.max(started.elapsed().as_millis());
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    slowest
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).max().unwrap()
    }

    #[test]
    fn several_devices_control_the_same_host() {
        let store = ConnectStore { pin: "654321".into(), ..Default::default() };
        let server = start_server(
            store,
            0,
            Arc::new(|op| match op {
                RpcRequest::Command(_) => RpcResponse::Ack(RemoteState::default()),
                _ => RpcResponse::State(RemoteState::default()),
            }),
            Arc::new(|| true),
        )
        .unwrap();
        four_at_once(&format!("127.0.0.1:{}", server.port()), "654321");
        assert_eq!(server.snapshot_store().peers.len(), 4);
    }

    /// The same against a real phone (see `drives_a_phone`).
    #[test]
    #[ignore]
    fn several_drive_a_phone() {
        println!("slowest {} ms", four_at_once(&std::env::var("KODA_ADDR").unwrap(), &std::env::var("KODA_PIN").unwrap()));
    }
}
