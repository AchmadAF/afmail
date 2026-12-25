//! Parsing email dan pembersihan HTML.
use base64::{Engine, prelude::BASE64_STANDARD};
use mail_parser::{Message, MessageParser, PartKind};
use std::{borrow::Cow, collections::HashMap};

pub struct Summary {
    pub from_name: String,
    pub from_addr: String,
    pub subject: String,
    pub preview: String,
    pub text: String,
    pub attachments: bool,
    /// Kode verifikasi yang ditemukan, atau kosong.
    pub code: String,
}

pub struct Attachment {
    pub index: usize,
    pub name: String,
    pub size: usize,
}

fn cut(s: &str, chars: usize) -> String {
    s.chars().take(chars).collect()
}
fn one_line(s: &str, chars: usize) -> String {
    // Karakter tak terlihat sering dipakai newsletter untuk mengisi pratinjau.
    let s = s.replace(['\u{200b}', '\u{200c}', '\u{200d}', '\u{34f}', '\u{ad}', '\u{feff}'], "");
    let mut out = String::new();
    for w in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
        if out.len() > chars * 4 {
            break;
        }
    }
    cut(&out, chars)
}

pub fn summary(raw: &[u8]) -> Summary {
    let Some(m) = MessageParser::default().parse(raw) else {
        return Summary {
            from_name: String::new(),
            from_addr: String::new(),
            subject: "(email tidak bisa dibaca)".into(),
            preview: String::new(),
            text: String::new(),
            attachments: false,
            code: String::new(),
        };
    };
    let from = m.from();
    let from = from.as_ref().and_then(|f| f.first());
    let text = m.text_bodies().collect::<Vec<_>>().join("\n");
    let subject = one_line(m.subject().unwrap_or(""), 500);
    Summary {
        code: find_code(&subject, &text).unwrap_or_default(),
        from_name: one_line(from.as_ref().and_then(|f| f.name()).unwrap_or(""), 200),
        from_addr: one_line(from.as_ref().and_then(|f| f.address()).unwrap_or(""), 300),
        subject,
        preview: one_line(&text, 180),
        text: cut(&text, 200_000),
        attachments: !attachments(&m).is_empty(),
    }
}

/// Frasa yang menandai email berisi kode sekali pakai. Kata "kode" saja tidak cukup: ada kode promo dan kode pos.
const CODE_PHRASES: [&str; 34] = [
    "otp", "2fa", "passcode", "one-time", "one time", "two-factor", "two-step", "kode verifikasi", "kode keamanan",
    "kode konfirmasi", "kode masuk", "kode login", "kode akses", "kode otentikasi", "kode autentikasi", "kode aktivasi",
    "kode rahasia", "kode sekali pakai", "sandi sekali pakai", "kode anda", "kode kamu", "verification code",
    "security code", "confirmation code", "login code", "log-in code", "sign-in code", "sign in code", "access code",
    "authentication code", "activation code", "your code", "single-use code", "verify your",
];

fn phrase_positions(low: &str) -> Vec<usize> {
    let word = |b: Option<&u8>| b.is_some_and(u8::is_ascii_alphanumeric);
    let bytes = low.as_bytes();
    let mut v: Vec<usize> = CODE_PHRASES
        .iter()
        .flat_map(|p| low.match_indices(p).map(|(i, p)| (i, i + p.len())))
        .filter(|&(a, b)| !(a > 0 && word(bytes.get(a - 1))) && !word(bytes.get(b)))
        .map(|(a, _)| a)
        .collect();
    // "123456 is your Facebook code"
    v.extend(low.match_indices("is your ").filter(|(i, _)| {
        low[*i..].char_indices().take(60).any(|(j, _)| low[i + j..].starts_with(" code"))
    }).map(|(i, _)| i));
    v
}

/// Mencari kode verifikasi: angka 4-8 digit (boleh 123-456 atau 123 456) atau campuran huruf besar dan angka,
/// yang letaknya paling dekat dengan salah satu frasa di atas.
fn find_code(subject: &str, text: &str) -> Option<String> {
    let all = format!("{subject}\n{}", cut(text, 4000));
    let low = all.to_ascii_lowercase();
    let phrases = phrase_positions(&low);
    if phrases.is_empty() {
        return None;
    }
    let b = all.as_bytes();
    let mut best: Option<(usize, String)> = None;
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_alphanumeric() {
            i += 1;
        }
        let mut code = all[start..i].to_string();
        let mut end = i;
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
        // Kelompok tiga angka: 123-456 atau 123 456, tetapi bukan potongan nomor yang lebih panjang.
        if code.len() == 3 && digits(&code) && matches!(b.get(i), Some(b'-' | b' ')) {
            let rest: String = all[i + 1..].chars().take_while(char::is_ascii_alphanumeric).collect();
            if rest.len() == 3 && digits(&rest) {
                end = i + 4;
                code += &rest;
            }
        }
        let numeric = digits(&code);
        let mixed = (6..=8).contains(&code.len())
            && code.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && code.bytes().any(|c| c.is_ascii_digit())
            && code.bytes().any(|c| c.is_ascii_uppercase());
        if !(numeric && (4..=8).contains(&code.len()) || mixed) {
            continue;
        }
        // Bagian dari URL, nominal, tanggal, nomor telepon, atau pecahan bukan kode.
        let before = all[..start].chars().next_back().unwrap_or(' ');
        let after = all[end..].chars().next().unwrap_or(' ');
        let after2 = all[end..].chars().nth(1).unwrap_or(' ');
        let google = before == '-' && all[..start].ends_with("G-");
        let glued = matches!(before, '/' | '=' | '&' | '#' | '%' | '_' | '@' | '$' | '+' | '€' | '£')
            || matches!(before, '-' | '.' | ',') && !google
            || matches!(after, '/' | '=' | '&' | '%' | '_' | '@' | '-')
            || matches!(after, '.' | ',' | ':') && after2.is_ascii_digit();
        let money = low[..start].trim_end().trim_end_matches('.').ends_with("rp");
        let year = numeric && code.len() == 4 && (code.starts_with("19") || code.starts_with("20"));
        if glued || money || year {
            continue;
        }
        let near = phrases.iter().map(|p| p.abs_diff(start)).min().unwrap_or(usize::MAX);
        if near <= 250 && best.as_ref().is_none_or(|(d, _)| near < *d) {
            best = Some((near, code));
        }
    }
    best.map(|(_, c)| c)
}

pub fn parse(raw: &[u8]) -> Option<Message<'_>> {
    MessageParser::default().parse(raw)
}

pub fn recipients(m: &Message) -> String {
    let mut v = Vec::new();
    for l in [m.to(), m.cc()].into_iter().flatten() {
        v.extend(l.mailboxes().filter_map(|a| a.address().map(str::to_string)));
    }
    v.join(", ")
}

fn cid(s: &str) -> &str {
    s.trim().trim_start_matches('<').trim_end_matches('>')
}

/// Gambar yang tertanam di isi email (dirujuk lewat cid) tidak dihitung sebagai lampiran.
pub fn attachments(m: &Message) -> Vec<Attachment> {
    let html: String = m.html_bodies().collect();
    m.attachments()
        .enumerate()
        .filter(|(_, p)| !p.content_id().is_some_and(|c| html.contains(&format!("cid:{}", cid(c)))))
        .map(|(index, p)| Attachment {
            index,
            name: p.attachment_name().map(|n| one_line(n, 200)).filter(|n| !n.is_empty()).unwrap_or_else(|| {
                if p.is_message() { "email.eml".into() } else { format!("lampiran-{}", index + 1) }
            }),
            size: if p.is_message() { p.raw_body().len() } else { p.decoded_len() },
        })
        .collect()
}

pub fn attachment_bytes(m: &Message, index: usize) -> Option<Vec<u8>> {
    let p = m.attachments().nth(index)?;
    Some(if p.is_message() { p.raw_body().to_vec() } else { p.decoded().into_owned() })
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn plain(text: &str) -> String {
    let mut out = String::from("<pre>");
    for tok in text.split_inclusive(char::is_whitespace) {
        let start = tok.find("https://").or_else(|| tok.find("http://"));
        if let Some(i) = start {
            let url = tok[i..].trim_end().trim_end_matches(['>', ')', ']', '.', ',', ';', '"', '\'']);
            let end = i + url.len();
            out += &format!("{}<a href=\"{1}\">{1}</a>{2}", escape(&tok[..i]), escape(url), escape(&tok[end..]));
        } else {
            out += &escape(tok);
        }
    }
    out + "</pre>"
}

const MAX_INLINE: usize = 10 << 20;

/// HTML siap tampil di iframe sandbox. Pengaman utamanya CSP + sandbox pada respons;
/// pembersihan ini lapisan kedua.
pub fn body_html(m: &Message) -> String {
    let mut html = String::new();
    for p in m.html_body() {
        match p.kind() {
            PartKind::Html => html += &p.text().unwrap_or_default(),
            PartKind::Text => html += &plain(&p.text().unwrap_or_default()),
            _ => {}
        }
    }
    // Isi HTML dan teks bisa hanya ada di salah satu daftar.
    if html.is_empty() {
        html = m.text_bodies().map(|t| plain(&t)).collect();
    }
    let mut images: HashMap<String, String> = HashMap::new();
    let mut total = 0;
    for p in m.parts() {
        let (Some(id), Some(ct)) = (p.content_id(), p.content_type()) else { continue };
        let sub = ct.subtype().unwrap_or("").to_ascii_lowercase();
        if !ct.ctype().eq_ignore_ascii_case("image") || !["png", "jpeg", "jpg", "gif", "webp", "bmp"].contains(&&*sub) {
            continue;
        }
        total += p.decoded_len();
        if total <= MAX_INLINE {
            images.insert(
                cid(id).to_string(),
                format!("data:image/{sub};base64,{}", BASE64_STANDARD.encode(p.decoded())),
            );
        }
    }
    let mut b = ammonia::Builder::default();
    b.add_tags(["font", "center", "u", "big"])
        .add_generic_attributes([
            "style", "align", "valign", "width", "height", "bgcolor", "color", "border", "cellpadding", "cellspacing",
            "dir", "face", "size",
        ])
        .add_url_schemes(["cid", "data"])
        .url_relative(ammonia::UrlRelative::Deny)
        .attribute_filter(move |tag, attr, value| -> Option<Cow<'_, str>> {
            let low = value.trim().to_ascii_lowercase();
            match (tag, attr) {
                ("img", "src") => {
                    if low.starts_with("cid:") {
                        return images.get(cid(&value.trim()[4..])).map(|s| Cow::Owned(s.clone()));
                    }
                    (low.starts_with("http") || low.starts_with("data:image/")).then_some(value.into())
                }
                (_, "href") => ["http:", "https:", "mailto:"].iter().any(|s| low.starts_with(s)).then_some(value.into()),
                _ => (!low.starts_with("data:") && !low.starts_with("cid:")).then_some(value.into()),
            }
        });
    b.clean(&html).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(body: &str) -> String {
        let raw = format!("From: a@b.c\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{body}");
        body_html(&parse(raw.as_bytes()).unwrap())
    }

    #[test]
    fn strips_active_content() {
        let h = html(
            "<script>alert(1)</script><img src=x onerror=alert(1)><a href='javascript:alert(1)'>x</a>\
             <a href='data:text/html,hi'>y</a><iframe src='https://e.vil'></iframe><form action=/x><input name=p></form>\
             <svg onload=alert(1)></svg><p style='color:red'>halo</p>",
        );
        for bad in ["script", "onerror", "javascript", "data:text", "iframe", "<form", "<input", "onload"] {
            assert!(!h.contains(bad), "{bad} lolos: {h}");
        }
        assert!(h.contains("halo") && h.contains("color"));
    }

    #[test]
    fn keeps_remote_images() {
        assert!(html("<img src='https://t.co/p.gif'>").contains("src=\"https://t.co/p.gif\""));
    }

    #[test]
    fn plain_text_is_escaped_and_linked() {
        let raw = b"From: a@b.c\r\n\r\n<b>x</b> (https://a.id/?a=1&b=2).\r\n";
        let h = body_html(&parse(raw).unwrap());
        assert!(h.contains("&lt;b&gt;") && h.contains("href=\"https://a.id/?a=1&amp;b=2\""), "{h}");
    }

    #[test]
    fn legacy_charset_and_encoded_headers() {
        let raw = b"From: =?iso-8859-1?Q?Jos=E9?= <j@b.c>\r\nSubject: =?utf-8?B?SGFsw7Mg8J+Yig==?=\r\n\
            Content-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\ncaf=E9\r\n";
        let s = summary(raw);
        assert_eq!((s.from_name.as_str(), s.subject.as_str(), s.preview.as_str()), ("José", "Haló 😊", "café"));
    }

    #[test]
    fn finds_verification_codes() {
        for (subject, text, want) in [
            ("Kode OTP 445566", "RAHASIA kode kamu 445566", "445566"),
            ("Kode verifikasi", "Kode verifikasi Anda adalah 8842. Berlaku sampai 2026.", "8842"),
            ("G-482913 is your Google verification code", "", "482913"),
            ("Masuk", "Gunakan kode masuk 123-456 dalam 10 menit", "123456"),
            ("Login", "Your code: 123 456", "123456"),
            ("12345 is your Facebook code", "", "12345"),
            ("Steam", "Here is your access code\n\nK7QF2X\n\nAccount 99887766554", "K7QF2X"),
            ("Kode OTP", "Transaksi Rp 1500000 di toko. Kode OTP: 771204", "771204"),
        ] {
            assert_eq!(find_code(subject, text).as_deref(), Some(want), "{subject} / {text}");
        }
        for (subject, text) in [
            ("Kode promo HEMAT50", "Diskon 500000 sampai 31122026"),
            ("Alamat", "Kode pos 40123"),
            ("Invoice 123456", "Total Rp 250.000"),
            ("Kode verifikasi", "Buka https://a.id/v/123456?x=998877 untuk lanjut"),
            ("Rapat 2026", "photoshop 123456"),
            ("Kode OTP é", "tidak ada angka ✅"),
        ] {
            assert_eq!(find_code(subject, text), None, "{subject} / {text}");
        }
    }

    #[test]
    fn garbage_does_not_panic() {
        for raw in [&b""[..], b"\xff\xfe\x00", b"Content-Type: multipart/mixed; boundary=x\r\n\r\n--x"] {
            summary(raw);
            if let Some(m) = parse(raw) {
                body_html(&m);
            }
        }
    }
}
