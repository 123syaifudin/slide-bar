//! Kode sambung pendek (pengganti QR panjang).
//!
//! Alur: PC membuka pendengar kecil di jaringan lokal selama 10 menit. Kodenya
//! `HHHH-PSSSSSS`: HHHH = dua oktet terakhir IP PC, P = nomor port, SSSSSS = rahasia acak.
//! HP (di Wi-Fi yang sama) menebak alamat PC dari awalan IP-nya sendiri, lalu meminta
//! data sambung memakai rahasia itu. Rahasia sekali pakai, kedaluwarsa 10 menit, dan
//! ditutup setelah 5 salah tebak. Token bot TIDAK pernah ada di dalam kodenya.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, UdpSocket};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::AppHandle;

const ALPHA: &[u8] = b"23456789ABCDEFGHJKMNPQRSTVWXYZ"; // 30 huruf, tanpa I L O U 0 1
const BASE_PORT: u16 = 47831;
const TTL: Duration = Duration::from_secs(600);

struct Active {
    secret: String,
    payload: String,
    until: Instant,
    tries: u8,
}
static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

pub fn enc_host(a: u8, b: u8) -> String {
    let mut n = (a as u32) * 256 + b as u32;
    let mut out = [0u8; 4];
    for i in (0..4).rev() {
        out[i] = ALPHA[(n % 30) as usize];
        n /= 30;
    }
    String::from_utf8_lossy(&out).into()
}

pub fn dec_host(s: &str) -> Option<(u8, u8)> {
    if s.len() != 4 {
        return None;
    }
    let mut n: u32 = 0;
    for c in s.bytes() {
        n = n * 30 + ALPHA.iter().position(|x| *x == c)? as u32;
    }
    if n > 65535 {
        return None;
    }
    Some(((n / 256) as u8, (n % 256) as u8))
}

fn rand_secret() -> String {
    let mut b = [0u8; 6];
    let _ = getrandom::getrandom(&mut b);
    b.iter().map(|x| ALPHA[(*x as usize) % 30] as char).collect()
}

fn local_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    s.local_addr().ok().map(|a| a.ip())
}

fn secret_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |x, (p, q)| x | (p ^ q)) == 0
}

fn serve(l: TcpListener) {
    let _ = l.set_nonblocking(true);
    loop {
        {
            let g = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
            match g.as_ref() {
                Some(a) if Instant::now() < a.until => {}
                _ => return,
            }
        }
        match l.accept() {
            Ok((mut s, _)) => {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
                let mut buf = [0u8; 1024];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let line = head.lines().next().unwrap_or("");
                let given = line.split("c=").nth(1).and_then(|r| r.split(|c| c == ' ' || c == '&').next()).unwrap_or("").to_string();
                let (code, body) = {
                    let mut g = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
                    let mut res = (403u16, json!({ "ok": false, "error": "Kode salah" }));
                    if let Some(a) = g.as_mut() {
                        if secret_eq(&a.secret, &given) {
                            res = (200, json!({ "ok": true, "pair": a.payload }));
                            *g = None; // sekali pakai
                        } else {
                            a.tries += 1;
                            if a.tries >= 5 {
                                *g = None;
                            }
                        }
                    }
                    res
                };
                let b = body.to_string();
                let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
            }
            Err(_) => std::thread::sleep(Duration::from_millis(80)),
        }
    }
}

#[tauri::command(async)]
pub fn pair_code_new(app: AppHandle) -> Result<Value, String> {
    let payload = crate::tg::pair_string(&app)?;
    let IpAddr::V4(ip) = local_ip().ok_or("Tidak terhubung ke jaringan")? else {
        return Err("Hanya jaringan IPv4 yang didukung".into());
    };
    let o = ip.octets();
    let mut listener = None;
    let mut port_ix = 0u8;
    for i in 0..10u8 {
        if let Ok(l) = TcpListener::bind(("0.0.0.0", BASE_PORT + i as u16)) {
            listener = Some(l);
            port_ix = i;
            break;
        }
    }
    let l = listener.ok_or("Port sambung sedang dipakai")?;
    let secret = rand_secret();
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Active { secret: secret.clone(), payload, until: Instant::now() + TTL, tries: 0 });
    std::thread::spawn(move || serve(l));
    let code = format!("{}{}-{}", enc_host(o[2], o[3]), ALPHA[port_ix as usize] as char, secret);
    Ok(json!({ "code": code, "expires": 600 }))
}

#[tauri::command]
pub fn pair_code_cancel() -> bool {
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_roundtrip() {
        for (a, b) in [(0u8, 0u8), (1, 17), (168, 255), (255, 255), (10, 3)] {
            assert_eq!(dec_host(&enc_host(a, b)), Some((a, b)));
        }
        assert!(dec_host("ZZZZ").is_none());
        assert!(dec_host("23").is_none());
    }
    #[test]
    fn secret_shape() {
        let s = rand_secret();
        assert_eq!(s.len(), 6);
        assert!(s.bytes().all(|c| ALPHA.contains(&c)));
        assert!(secret_eq("ABC", "ABC") && !secret_eq("ABC", "ABD"));
    }
}
