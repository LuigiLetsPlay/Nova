//! Geheimnisse verschlüsselt auf der Platte ablegen.
//!
//! Unter Windows über DPAPI (`CryptProtectData`): Der Schlüssel hängt an deinem Windows-Konto. Wer die Datei
//! kopiert (anderer Benutzer, ausgebaute Platte, Backup, Cloud-Sync), kann damit nichts anfangen. Ehrlich: Ein
//! Programm, das unter *deinem* Konto läuft, kann sie genauso entschlüsseln wie Nova – davor schützt DPAPI nicht.
//! Auf anderen Systemen (Tests im Container) bleibt der Wert, wie er ist.

use base64::Engine;

pub const PREFIX: &str = "dpapi:";

/// Verschlüsselt einen Text für die Platte. Ohne DPAPI (kein Windows) unverändert.
pub fn seal_str(plain: &str) -> String {
    if plain.is_empty() || plain.starts_with(PREFIX) {
        return plain.to_string();
    }
    match protect(plain.as_bytes()) {
        Some(ct) => format!("{PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(ct)),
        None => plain.to_string(),
    }
}

/// Gegenstück zu [`seal_str`]. Unverschlüsselte (alte) Werte kommen unverändert zurück.
pub fn open_str(stored: &str) -> String {
    let Some(b64) = stored.strip_prefix(PREFIX) else { return stored.to_string() };
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .ok()
        .and_then(|ct| unprotect(&ct))
        .and_then(|p| String::from_utf8(p).ok())
        .unwrap_or_default()
}

#[cfg(windows)]
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: Ein- und Ausgabepuffer sind gültig; der Ausgabepuffer wird unten mit LocalFree freigegeben.
    let ok = unsafe {
        CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
    };
    take_blob(ok != 0, out)
}

#[cfg(windows)]
pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: wie oben
    let ok = unsafe {
        CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
    };
    take_blob(ok != 0, out)
}

#[cfg(windows)]
fn take_blob(ok: bool, out: windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB) -> Option<Vec<u8>> {
    if !ok || out.pbData.is_null() {
        return None;
    }
    // SAFETY: DPAPI hat `cbData` Bytes an `pbData` angelegt.
    let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { windows_sys::Win32::Foundation::LocalFree(out.pbData as _) };
    Some(v)
}

#[cfg(not(windows))]
pub fn protect(_data: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(not(windows))]
pub fn unprotect(_data: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_values_survive() {
        // ohne Windows bleibt alles lesbar, alte unverschlüsselte Werte auch
        assert_eq!(open_str(&seal_str("sk-123")), "sk-123");
        assert_eq!(open_str("alt-unverschluesselt"), "alt-unverschluesselt");
        assert_eq!(seal_str(""), "");
    }
}
