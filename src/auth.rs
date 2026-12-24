use crate::Error;
use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305,
    aead::{Aead, Payload},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("sumber acak sistem tidak tersedia");
    b
}
pub fn token() -> String {
    hex::encode(random::<32>())
}
pub fn sha(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// Email akun diikat sebagai AAD, jadi ciphertext tidak bisa ditukar antar akun.
pub fn seal(key: &[u8; 32], email: &str, secret: &str) -> Result<Vec<u8>, Error> {
    let nonce = random::<24>();
    let ct = XChaCha20Poly1305::new(key.into())
        .encrypt(&nonce.into(), Payload { msg: secret.as_bytes(), aad: email.as_bytes() })
        .map_err(|_| "enkripsi gagal")?;
    Ok([&nonce[..], &ct].concat())
}
pub fn open(key: &[u8; 32], email: &str, blob: &[u8]) -> Option<String> {
    let (nonce, ct) = blob.split_at_checked(24)?;
    let nonce: [u8; 24] = nonce.try_into().ok()?;
    let pt = XChaCha20Poly1305::new(key.into())
        .decrypt(&nonce.into(), Payload { msg: ct, aad: email.as_bytes() })
        .ok()?;
    String::from_utf8(pt).ok()
}

// Argon2 memakai ~19 MB per hitungan; batasi supaya login massal tidak menghabiskan memori.
static HASHING: Semaphore = Semaphore::const_new(2);

fn hash(p: &str) -> Result<String, Error> {
    Ok(Argon2::default().hash_password(p.as_bytes()).map_err(|e| e.to_string())?.to_string())
}
pub async fn hash_password(p: String) -> Result<String, Error> {
    let _permit = HASHING.acquire().await?;
    tokio::task::spawn_blocking(move || hash(&p)).await?
}
/// `stored` kosong berarti user tidak ada; hash tiruan tetap dihitung agar waktunya sama.
pub async fn verify_password(p: String, stored: Option<String>) -> Result<bool, Error> {
    static DUMMY: LazyLock<String> = LazyLock::new(|| hash("tiruan").expect("argon2"));
    let _permit = HASHING.acquire().await?;
    Ok(tokio::task::spawn_blocking(move || {
        let known = stored.is_some();
        let stored = stored.unwrap_or_else(|| DUMMY.clone());
        let ok = PasswordHash::new(&stored)
            .is_ok_and(|h| Argon2::default().verify_password(p.as_bytes(), &h).is_ok());
        ok && known
    })
    .await?)
}

pub fn valid_username(s: &str) -> Result<String, String> {
    let s = s.trim().to_lowercase();
    if (3..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        Ok(s)
    } else {
        Err("Username harus 3-32 karakter: huruf, angka, titik, garis bawah, atau strip.".into())
    }
}
pub fn valid_password(s: &str) -> Result<(), String> {
    if s.chars().count() < 10 {
        Err("Password minimal 10 karakter.".into())
    } else if s.len() > 256 {
        Err("Password terlalu panjang.".into())
    } else {
        Ok(())
    }
}

/// Menghitung kegagalan login dalam jendela 15 menit.
#[derive(Default)]
pub struct Limiter(Mutex<HashMap<String, (u32, Instant)>>);
const WINDOW: Duration = Duration::from_secs(15 * 60);

impl Limiter {
    /// Mencatat satu percobaan; `false` bila salah satu batas terlampaui.
    pub fn hit(&self, keys: &[(String, u32)]) -> bool {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() > 10_000 {
            m.retain(|_, (_, t)| t.elapsed() < WINDOW);
        }
        let mut ok = true;
        for (k, max) in keys {
            let e = m.entry(k.clone()).or_insert((0, Instant::now()));
            if e.1.elapsed() >= WINDOW {
                *e = (0, Instant::now());
            }
            e.0 = e.0.saturating_add(1);
            ok &= e.0 <= *max;
        }
        ok
    }
    pub fn clear(&self, keys: &[(String, u32)]) {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for (k, _) in keys {
            m.remove(k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_bound_to_key_and_email() {
        let k = random();
        let b = seal(&k, "a@gmail.com", "rahasia").unwrap();
        assert_eq!(open(&k, "a@gmail.com", &b).as_deref(), Some("rahasia"));
        assert_eq!(open(&k, "b@gmail.com", &b), None);
        assert_eq!(open(&random(), "a@gmail.com", &b), None);
        assert_eq!(open(&k, "a@gmail.com", &b[..10]), None);
    }

    #[test]
    fn limiter_blocks_then_clears() {
        let l = Limiter::default();
        let k = [("x".to_string(), 2)];
        assert!(l.hit(&k) && l.hit(&k) && !l.hit(&k));
        l.clear(&k);
        assert!(l.hit(&k));
    }
}
