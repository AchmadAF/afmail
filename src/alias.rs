//! Variasi alamat Gmail yang tetap masuk ke mailbox yang sama.
use crate::auth::random;
use std::collections::HashSet;

pub const MAX: usize = 100;

/// Gmail mengabaikan titik hanya di domain miliknya; di domain Workspace alamatnya bisa milik orang lain.
pub fn dots_work(email: &str) -> bool {
    email.ends_with("@gmail.com") || email.ends_with("@googlemail.com")
}

fn split(email: &str) -> Option<(&str, &str)> {
    let (local, domain) = email.rsplit_once('@')?;
    Some((local.split('+').next()?, domain))
}

/// Jumlah variasi titik yang mungkin, di luar alamat aslinya.
pub fn dot_total(email: &str) -> u64 {
    let len = split(email).map_or(0, |(l, _)| l.chars().filter(|c| *c != '.').count());
    if (1..=60).contains(&len) { (1 << (len - 1)) - 1 } else { 0 }
}

pub fn dots(email: &str, n: usize) -> Vec<String> {
    let Some((local, domain)) = split(email).filter(|_| dots_work(email)) else { return Vec::new() };
    let letters: Vec<char> = local.chars().filter(|c| *c != '.').collect();
    let total = dot_total(email);
    let build = |mask: u64| {
        let mut s = String::new();
        for (i, c) in letters.iter().enumerate() {
            if i > 0 && mask >> (i - 1) & 1 == 1 {
                s.push('.');
            }
            s.push(*c);
        }
        s
    };
    let n = n.min(MAX).min(total as usize);
    let mut seen = HashSet::from([local.to_string()]);
    let mut out = Vec::new();
    // Bila hampir semua variasi diminta, urutkan saja semuanya; selain itu ambil acak.
    if total <= 2 * MAX as u64 {
        let start = u64::from_le_bytes(random()) % (total + 1);
        for i in 0..=total {
            let s = build((start + i) % (total + 1));
            if out.len() < n && seen.insert(s.clone()) {
                out.push(format!("{s}@{domain}"));
            }
        }
    } else {
        while out.len() < n {
            let s = build(u64::from_le_bytes(random()) & total);
            if seen.insert(s.clone()) {
                out.push(format!("{s}@{domain}"));
            }
        }
    }
    out
}

/// Hanya karakter yang diterima hampir semua formulir pendaftaran.
pub fn clean_tag(tag: &str) -> String {
    let t: String = tag.trim().to_lowercase().chars().map(|c| if c == ' ' { '-' } else { c }).collect();
    let t: String = t.chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).take(24).collect();
    t.trim_matches(['.', '-', '_']).to_string()
}

pub fn plus(email: &str, tag: &str, n: usize) -> Vec<String> {
    let Some((local, domain)) = split(email) else { return Vec::new() };
    let (tag, n) = (clean_tag(tag), n.clamp(1, MAX));
    if !tag.is_empty() {
        return if n == 1 {
            vec![format!("{local}+{tag}@{domain}")]
        } else {
            (1..=n).map(|i| format!("{local}+{tag}{i}@{domain}")).collect()
        };
    }
    let mut seen = HashSet::new();
    while seen.len() < n {
        // Tanpa 0, 1, i, l, o yang mudah tertukar saat diketik ulang.
        let set = b"abcdefghjkmnpqrstuvwxyz23456789";
        seen.insert(random::<6>().iter().map(|b| set[*b as usize % set.len()] as char).collect::<String>());
    }
    seen.into_iter().map(|t| format!("{local}+{t}@{domain}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_variants_are_unique_and_same_mailbox() {
        for (email, n, want) in [("budi@gmail.com", 100, 7), ("bu.di@gmail.com", 100, 7), ("a@gmail.com", 5, 0), ("budisantoso@gmail.com", 50, 50)] {
            let v = dots(email, n);
            assert_eq!(v.len(), want, "{email}");
            assert_eq!(v.iter().collect::<HashSet<_>>().len(), want);
            let strip = |s: &str| s.replace(".com", "").replace('.', "");
            for a in &v {
                assert!(a != email && strip(a) == strip(email), "{a}");
                assert!(!a.starts_with('.') && !a.contains("..") && !a.contains(".@"), "{a}");
            }
        }
        assert!(dots("budi@kantor.co.id", 5).is_empty());
    }

    #[test]
    fn plus_variants() {
        assert_eq!(plus("budi@gmail.com", " Toko Online! ", 1), ["budi+toko-online@gmail.com"]);
        assert_eq!(plus("budi@gmail.com", "x", 2), ["budi+x1@gmail.com", "budi+x2@gmail.com"]);
        assert_eq!(plus("budi@gmail.com", "", 100).iter().collect::<HashSet<_>>().len(), 100);
        assert_eq!(plus("budi@gmail.com", "<@>", 1)[0].len(), "budi+xxxxxx@gmail.com".len());
    }
}
