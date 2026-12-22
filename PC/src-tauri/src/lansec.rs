//! Sambungan terenkripsi antar komputer (Berbagi jaringan v2).
//!
//! Memakai Noise Protocol (pola XX, X25519 + AES-256-GCM + SHA-256) lewat pustaka `snow`:
//! kedua pihak membuktikan kunci perangkatnya, isi tidak bisa dibaca atau diubah di jalan, dan
//! kunci sesi baru dibuat untuk tiap sambungan. Kunci perangkat dicatat saat pertama bertemu;
//! bila suatu hari berubah, sambungan ditolak dan pengguna diberi tahu.

use std::io::{Error, ErrorKind, Read, Write};

use serde_json::Value;

pub const MAGIC: &[u8; 4] = b"DCL2";
const PATTERN: &str = "Noise_XX_25519_AESGCM_SHA256";
const PLAIN: usize = 60_000;

pub fn new_key() -> Option<Vec<u8>> {
    snow::Builder::new(PATTERN.parse().ok()?).generate_keypair().ok().map(|k| k.private)
}

fn io(e: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::InvalidData, e.to_string())
}

fn put<S: Write>(s: &mut S, b: &[u8]) -> std::io::Result<()> {
    let mut v = Vec::with_capacity(b.len() + 2);
    v.extend_from_slice(&(b.len() as u16).to_be_bytes());
    v.extend_from_slice(b);
    s.write_all(&v)
}

fn take<S: Read>(s: &mut S) -> std::io::Result<Vec<u8>> {
    let mut n = [0u8; 2];
    s.read_exact(&mut n)?;
    let mut b = vec![0u8; u16::from_be_bytes(n) as usize];
    s.read_exact(&mut b)?;
    Ok(b)
}

pub struct Secure<S> {
    s: S,
    t: snow::TransportState,
    buf: Vec<u8>,
    at: usize,
    /// kunci perangkat lawan dan data dirinya (sudah terbukti miliknya)
    pub remote_key: Vec<u8>,
    pub remote: Value,
}

/// Jabat tangan. `client` = pihak yang menghubungi (MAGIC sudah/akan dikirim di sini).
/// `me` = data diri singkat (JSON) yang dikirim terenkripsi ke lawan.
pub fn handshake<S: Read + Write>(mut s: S, sk: &[u8], client: bool, me: &Value) -> std::io::Result<Secure<S>> {
    let b = snow::Builder::new(PATTERN.parse().map_err(io)?).local_private_key(sk).map_err(io)?.prologue(MAGIC).map_err(io)?;
    let mut hs = if client { b.build_initiator() } else { b.build_responder() }.map_err(io)?;
    let me = me.to_string();
    let mut out = vec![0u8; 8192];
    let remote: Vec<u8>;
    if client {
        s.write_all(MAGIC)?;
        let n = hs.write_message(&[], &mut out).map_err(io)?;
        put(&mut s, &out[..n])?;
        let m = take(&mut s)?;
        let mut p = vec![0u8; m.len()];
        let n = hs.read_message(&m, &mut p).map_err(io)?;
        remote = p[..n].to_vec();
        let n = hs.write_message(me.as_bytes(), &mut out).map_err(io)?;
        put(&mut s, &out[..n])?;
    } else {
        let m = take(&mut s)?;
        let mut p = vec![0u8; m.len().max(16)];
        hs.read_message(&m, &mut p).map_err(io)?;
        let n = hs.write_message(me.as_bytes(), &mut out).map_err(io)?;
        put(&mut s, &out[..n])?;
        let m = take(&mut s)?;
        let mut p = vec![0u8; m.len()];
        let n = hs.read_message(&m, &mut p).map_err(io)?;
        remote = p[..n].to_vec();
    }
    let remote_key = hs.get_remote_static().ok_or_else(|| io("tanpa kunci"))?.to_vec();
    let t = hs.into_transport_mode().map_err(io)?;
    Ok(Secure { s, t, buf: Vec::new(), at: 0, remote_key, remote: serde_json::from_slice(&remote).map_err(io)? })
}

impl<S: Read> Read for Secure<S> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.at >= self.buf.len() {
            let c = match take(&mut self.s) {
                Ok(c) => c,
                Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(0),
                Err(e) => return Err(e),
            };
            self.buf.resize(c.len(), 0);
            let n = self.t.read_message(&c, &mut self.buf).map_err(io)?;
            self.buf.truncate(n);
            self.at = 0;
        }
        let n = (self.buf.len() - self.at).min(out.len());
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl<S: Write> Write for Secure<S> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let n = b.len().min(PLAIN);
        if n == 0 {
            return Ok(0);
        }
        let mut c = vec![0u8; n + 16];
        let k = self.t.write_message(&b[..n], &mut c).map_err(io)?;
        put(&mut self.s, &c[..k])?;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.s.flush()
    }
}

/// Kode keamanan 12 angka dari dua kunci perangkat; sama di kedua layar bila tidak ada penyusup.
pub fn code(a: &[u8], b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let (x, y) = if a <= b { (a, b) } else { (b, a) };
    let h = Sha256::new().chain_update(b"deckcraft-kode|").chain_update(x).chain_update(y).finalize();
    (0..3).map(|i| format!("{:04}", u32::from_be_bytes([h[i * 4], h[i * 4 + 1], h[i * 4 + 2], h[i * 4 + 3]]) % 10_000)).collect::<Vec<_>>().join(" ")
}

pub fn public_of(sk: &[u8]) -> Vec<u8> {
    let mut k = [0u8; 32];
    if sk.len() == 32 {
        k.copy_from_slice(sk);
    }
    curve25519_dalek::montgomery::MontgomeryPoint::mul_base_clamped(k).to_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn bolak_balik_terenkripsi() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let (ka, kb) = (new_key().unwrap(), new_key().unwrap());
        let kb2 = kb.clone();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut m = [0u8; 4];
            s.read_exact(&mut m).unwrap();
            assert_eq!(&m, MAGIC);
            let mut c = handshake(s, &kb2, false, &json!({ "id": "b" })).unwrap();
            let mut got = vec![0u8; 200_000];
            c.read_exact(&mut got).unwrap();
            c.write_all(b"terima").unwrap();
            (c.remote.clone(), c.remote_key.clone(), got.iter().map(|x| *x as u64).sum::<u64>())
        });
        let mut c = handshake(TcpStream::connect(addr).unwrap(), &ka, true, &json!({ "id": "a" })).unwrap();
        assert_eq!(c.remote["id"], "b");
        assert_eq!(c.remote_key, public_of(&kb));
        let data: Vec<u8> = (0..200_000).map(|i| (i % 251) as u8).collect();
        c.write_all(&data).unwrap();
        let mut r = Vec::new();
        c.read_to_end(&mut r).unwrap();
        assert_eq!(r, b"terima");
        let (who, key, sum) = t.join().unwrap();
        assert_eq!((who["id"].as_str(), key), (Some("a"), public_of(&ka)));
        assert_eq!(sum, data.iter().map(|x| *x as u64).sum::<u64>());
        assert_eq!(code(&ka, &kb), code(&kb, &ka));
        assert_eq!(code(&ka, &kb).len(), 14);
    }

    #[test]
    fn data_yang_diubah_ditolak() {
        // pasangan status transport lewat memori, lalu satu bit dirusak
        let (ka, kb) = (new_key().unwrap(), new_key().unwrap());
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut m = [0u8; 4];
            s.read_exact(&mut m).unwrap();
            let mut c = handshake(s, &kb, false, &json!({})).unwrap();
            c.read(&mut [0u8; 10])
        });
        let mut c = handshake(TcpStream::connect(addr).unwrap(), &ka, true, &json!({})).unwrap();
        let mut b = vec![0u8; 21];
        let n = c.t.write_message(b"halo!", &mut b).unwrap();
        b[2] ^= 1;
        put(&mut c.s, &b[..n]).unwrap();
        assert!(t.join().unwrap().is_err());
    }
}
