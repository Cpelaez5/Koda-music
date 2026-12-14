//! Secrets at rest (account sessions), sealed by the operating system so that a copied file is
//! useless anywhere else.
//!
//! - **Windows**: DPAPI, bound to this Windows user account.
//! - **Android**: AES-256-GCM with a key that lives in the Android Keystore and never leaves it
//!   (see `KodaBridge.vaultSeal` / `vaultOpen`).
//!
//! Elsewhere nothing is sealed (`None`), and callers then keep the secret in memory only.

/// Extra input bound into every seal: another app sealing with DPAPI can't open Koda's blobs.
#[cfg(windows)]
const ENTROPY: &[u8] = b"Koda vault v1";

pub fn seal(plain: &[u8]) -> Option<Vec<u8>> {
    #[cfg(windows)]
    return dpapi(plain, true);
    #[cfg(target_os = "android")]
    return crate::android::vault(plain, true);
    #[cfg(not(any(windows, target_os = "android")))]
    {
        let _ = plain;
        None
    }
}

pub fn open(sealed: &[u8]) -> Option<Vec<u8>> {
    #[cfg(windows)]
    return dpapi(sealed, false);
    #[cfg(target_os = "android")]
    return crate::android::vault(sealed, false);
    #[cfg(not(any(windows, target_os = "android")))]
    {
        let _ = sealed;
        None
    }
}

/// Writes `plain` sealed to `path` (atomically: a crash never leaves half a file).
pub fn write_file(path: &std::path::Path, plain: &[u8]) -> bool {
    let Some(sealed) = seal(plain) else { return false };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, sealed).is_ok() && std::fs::rename(&tmp, path).is_ok()
}

pub fn read_file(path: &std::path::Path) -> Option<Vec<u8>> {
    open(&std::fs::read(path).ok()?)
}

#[cfg(windows)]
fn dpapi(input: &[u8], protect: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let data_in = CRYPT_INTEGER_BLOB { cbData: u32::try_from(input.len()).ok()?, pbData: input.as_ptr() as *mut u8 };
    let entropy = CRYPT_INTEGER_BLOB { cbData: ENTROPY.len() as u32, pbData: ENTROPY.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: the blobs point at live buffers for the duration of the call; the output buffer is
    // allocated by the system, copied out, then freed with LocalFree as DPAPI requires.
    unsafe {
        let ok = if protect {
            CryptProtectData(&data_in, std::ptr::null(), &entropy, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&data_in, std::ptr::null_mut(), &entropy, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        Some(bytes)
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn sealed_secrets_round_trip_and_are_not_plain() {
        let secret = b"SAPISID=abc123; __Secure-3PAPISID=def456";
        let sealed = super::seal(secret).expect("DPAPI available");
        assert!(!sealed.windows(secret.len()).any(|w| w == secret), "the secret is not stored as is");
        assert_eq!(super::open(&sealed).as_deref(), Some(&secret[..]));
        let mut tampered = sealed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xff;
        assert!(super::open(&tampered).is_none(), "a modified blob is refused");

        let path = std::env::temp_dir().join(format!("koda-vault-test-{}.bin", std::process::id()));
        assert!(super::write_file(&path, secret));
        assert_eq!(super::read_file(&path).as_deref(), Some(&secret[..]));
        std::fs::remove_file(&path).ok();
    }
}
