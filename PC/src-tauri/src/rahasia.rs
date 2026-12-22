//! Enkripsi rahasia (kunci AI, token Google/Telegram) dengan DPAPI: hanya akun Windows yang sama
//! di laptop yang sama yang bisa membukanya. Di luar Windows (hanya untuk uji) data apa adanya.

#[cfg(windows)]
pub fn dpapi(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    use windows::Win32::{
        Foundation::{LocalFree, HLOCAL},
        Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB},
    };
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Some(v)
    }
}
#[cfg(not(windows))]
pub fn dpapi(data: &[u8], _protect: bool) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

#[cfg(all(test, windows))]
mod windows_tests {
    /// Kunci tersimpan terenkripsi dan kembali utuh.
    #[test]
    fn dpapi_bolak_balik() {
        let e = super::dpapi(b"sk-rahasia", true).unwrap();
        assert!(!e.windows(10).any(|w| w == b"sk-rahasia"));
        assert_eq!(super::dpapi(&e, false).unwrap(), b"sk-rahasia");
        assert!(super::dpapi(b"bukan data", false).is_none());
    }
}
