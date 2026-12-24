use crate::web::{AccountRow, Me, Row, UserRow};
use maud::{DOCTYPE, Html as Markup, html};

pub fn time(ts: i64) -> Markup {
    let t = chrono::DateTime::from_timestamp(ts, 0).unwrap_or_default();
    // Tampil UTC tanpa JavaScript; app.js mengubahnya ke waktu perangkat.
    html! { time datetime=(t.to_rfc3339()) { (t.format("%d-%m-%Y %H:%M")) " UTC" } }
}

fn head(title: &str) -> Markup {
    html! {
        meta charset="utf-8";
        meta name="viewport" content="width=device-width,initial-scale=1";
        meta name="robots" content="noindex";
        title { (title) " · afmail" }
        link rel="icon" href="/static/icon.svg";
        link rel="stylesheet" href="/static/app.css";
        script src="/static/app.js" defer {}
    }
}

pub fn login(error: Option<&str>) -> Markup {
    html! {
        (DOCTYPE) html lang="id" { head { (head("Masuk")) } body.login {
            main.card {
                h1 { "afmail" }
                @if let Some(e) = error { p.alert role="alert" { (e) } }
                form method="post" action="/login" {
                    label { "Username" input name="username" autocomplete="username" autocapitalize="none" required autofocus; }
                    label { "Password" input type="password" name="password" autocomplete="current-password" required; }
                    button.primary { "Masuk" }
                }
            }
        } }
    }
}

pub fn page(me: &Me, title: &str, tab: &str, body: Markup) -> Markup {
    let link = |href: &str, name: &str, key: &str| html! { a href=(href) aria-current=[(tab == key).then_some("page")] { (name) } };
    html! {
        (DOCTYPE) html lang="id" { head { (head(title)) } body {
            header {
                a.brand href="/" { "afmail" }
                nav {
                    (link("/", "Inbox", "inbox"))
                    @if me.admin { (link("/accounts", "Akun", "accounts")) (link("/users", "User", "users")) }
                    (link("/password", "Password", "password"))
                }
                form method="post" action="/logout" { (csrf(me)) button title=(me.username) { "Keluar" } }
            }
            (body)
        } }
    }
}

pub fn csrf(me: &Me) -> Markup {
    html! { input type="hidden" name="csrf" value=(me.csrf); }
}

pub fn notice(ok: Option<&str>, error: Option<&str>) -> Markup {
    html! {
        @if let Some(m) = ok { p.ok role="status" { (m) } }
        @if let Some(m) = error { p.alert role="alert" { (m) } }
    }
}

pub fn message(me: &Me, title: &str, text: &str) -> Markup {
    page(me, title, "", html! { main.narrow { h1 { (title) } p { (text) } p { a href="/" { "Kembali ke inbox" } } } })
}

fn status(a: &AccountRow) -> (&'static str, &'static str) {
    if a.paused {
        return ("paused", "Dijeda");
    }
    match a.status.as_str() {
        "ok" => ("good", "Tersambung"),
        "syncing" => ("busy", "Menyinkronkan"),
        "auth" => ("bad", "Login ditolak"),
        "error" => ("bad", "Gangguan, mencoba lagi"),
        _ => ("busy", "Menunggu giliran"),
    }
}

pub struct Inbox<'a> {
    pub accounts: &'a [AccountRow],
    pub rows: &'a [Row],
    pub acc: Option<i64>,
    pub q: &'a str,
    pub paged: bool,
    pub next: Option<String>,
}

pub fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

pub fn inbox(me: &Me, v: Inbox) -> Markup {
    let qs = |acc: Option<i64>| {
        let mut s = String::from("/?");
        if let Some(a) = acc {
            s += &format!("acc={a}&");
        }
        if !v.q.is_empty() {
            s += &format!("q={}&", enc(v.q));
        }
        s.pop();
        s
    };
    let unread: i64 = v.accounts.iter().map(|a| a.unread).sum();
    page(me, "Inbox", "inbox", html! {
        div.layout {
            aside data-live="side" {
                a.box href=(qs(None)) aria-current=[v.acc.is_none().then_some("true")] {
                    span.name { "Semua" } @if unread > 0 { span.count { (unread) } }
                }
                @for a in v.accounts {
                    @let (class, text) = status(a);
                    a.box href=(qs(Some(a.id))) title=(format!("{} · {text}", a.email)) aria-current=[(v.acc == Some(a.id)).then_some("true")] {
                        span.swatch style=(format!("background:{}", a.color)) {}
                        span.name { (a.label) }
                        @if class != "good" { span.state.(class) { (text) } }
                        @if a.unread > 0 { span.count { (a.unread) } }
                    }
                }
            }
            main {
                form.search method="get" action="/" role="search" {
                    @if let Some(a) = v.acc { input type="hidden" name="acc" value=(a); }
                    input type="search" name="q" value=(v.q) placeholder="Cari pengirim, subjek, atau isi" aria-label="Cari email";
                    button { "Cari" }
                }
                div data-live=[(!v.paged).then_some("list")] {
                    @if v.rows.is_empty() {
                        p.empty {
                            @if v.accounts.is_empty() {
                                @if me.admin { "Belum ada akun Gmail. " a href="/accounts" { "Tambah akun" } }
                                @else { "Kamu belum diberi akses ke mailbox mana pun. Hubungi admin." }
                            } @else if !v.q.is_empty() { "Tidak ada email yang cocok." }
                            @else { "Belum ada email." }
                        }
                    }
                    ul.mails { @for r in v.rows {
                        li.unread[r.unread] { a href=(format!("/m/{}", r.id)) {
                            span.swatch style=(format!("background:{}", r.color)) {}
                            span.from { (if r.from_name.is_empty() { &r.from_addr } else { &r.from_name }) }
                            span.what {
                                @if r.unread { span.sr { "Belum dibaca. " } }
                                span.subject { (if r.subject.is_empty() { "(tanpa subjek)" } else { &r.subject }) }
                                span.preview { (r.preview) }
                            }
                            @if r.attachments { span.clip { "Lampiran" } }
                            span.label { (r.label) }
                            (time(r.date))
                        } }
                    } }
                    @if let Some(n) = &v.next {
                        @let base = qs(v.acc);
                        p.more { a href=(format!("{base}{}before={n}", if base.contains('?') { "&" } else { "?" })) { "Email lebih lama" } }
                    }
                }
            }
        }
    })
}

pub struct Reading<'a> {
    pub row: &'a Row,
    pub to: &'a str,
    pub files: &'a [crate::mail::Attachment],
    pub remote: bool,
    pub images: bool,
}

fn size(n: usize) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{} KB", n / 1024),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

pub fn read(me: &Me, v: Reading) -> Markup {
    let r = v.row;
    let subject = if r.subject.is_empty() { "(tanpa subjek)" } else { &r.subject };
    page(me, subject, "", html! {
        main.reading {
            a.back href="/" { "← Inbox" }
            h1 { (subject) }
            dl {
                dt { "Dari" } dd { b { (r.from_name) } " " (r.from_addr) }
                dt { "Kepada" } dd { (v.to) }
                dt { "Mailbox" } dd { span.swatch style=(format!("background:{}", r.color)) {} " " (r.label) }
                dt { "Waktu" } dd { (time(r.date)) }
            }
            @if !v.files.is_empty() { ul.files { @for f in v.files {
                li { a href=(format!("/m/{}/a/{}", r.id, f.index)) download { (f.name) " " small { (size(f.size)) } } }
            } } }
            @if v.remote && !v.images {
                p.hint { "Gambar dari luar diblokir supaya pengirim tidak tahu email ini dibuka. "
                    a href=(format!("/m/{}?images=1", r.id)) { "Tampilkan gambar" } }
            }
            iframe title="Isi email" sandbox="allow-popups allow-popups-to-escape-sandbox" referrerpolicy="no-referrer"
                src=(format!("/m/{}/body{}", r.id, if v.images { "?images=1" } else { "" })) {}
        }
    })
}

pub fn accounts(me: &Me, list: &[AccountRow], ok: Option<&str>, error: Option<&str>, email: &str) -> Markup {
    page(me, "Akun Gmail", "accounts", html! {
        main.narrow {
            h1 { "Akun Gmail" }
            (notice(ok, error))
            section.card {
                h2 { "Tambah akun" }
                p.hint { "Aktifkan Verifikasi 2 Langkah di akun Google, lalu buat App Password di "
                    a href="https://myaccount.google.com/apppasswords" target="_blank" rel="noopener noreferrer" { "myaccount.google.com/apppasswords" } "." }
                form method="post" action="/accounts" {
                    (csrf(me))
                    label { "Alamat Gmail" input type="email" name="email" value=(email) autocomplete="off" required; }
                    label { "App Password (16 huruf)" input type="password" name="secret" autocomplete="new-password" required; }
                    label { "Label (opsional)" input name="label" maxlength="40"; }
                    button.primary { "Tes login dan tambah" }
                }
            }
            @for a in list {
                @let (class, text) = status(a);
                section.card {
                    h2 { span.swatch style=(format!("background:{}", a.color)) {} " " (a.label) }
                    p { (a.email) }
                    div data-live=(format!("acc-{}", a.id)) {
                        p { span.state.(class) { (text) } @if let Some(t) = a.synced { " · terakhir sinkron " (time(t)) } }
                        @if !a.paused && !a.error.is_empty() { p.alert { (a.error) } }
                    }
                    div.actions {
                        form method="post" action=(format!("/accounts/{}/pause", a.id)) {
                            (csrf(me))
                            input type="hidden" name="paused" value=(if a.paused { "0" } else { "1" });
                            button { (if a.paused { "Lanjutkan" } else { "Jeda" }) }
                        }
                        @if !a.paused { form method="post" action=(format!("/accounts/{}/pause", a.id)) {
                            (csrf(me)) input type="hidden" name="paused" value="0"; button { "Sambungkan ulang" }
                        } }
                    }
                    details { summary { "Ubah" }
                        form method="post" action=(format!("/accounts/{}", a.id)) {
                            (csrf(me))
                            label { "Label" input name="label" value=(a.label) maxlength="40"; }
                            label { "Warna" input type="color" name="color" value=(a.color); }
                            label { "App Password baru (kosongkan bila tidak diganti)" input type="password" name="secret" autocomplete="new-password"; }
                            button.primary { "Simpan" }
                        }
                    }
                    details { summary.danger { "Hapus" }
                        p { "App Password dan salinan email akun ini dihapus dari server. Email di Gmail tidak berubah. Setelah itu, cabut juga App Password-nya di akun Google." }
                        form method="post" action=(format!("/accounts/{}/delete", a.id)) { (csrf(me)) button.danger { "Ya, hapus " (a.email) } }
                    }
                }
            }
        }
    })
}

pub fn users(me: &Me, list: &[UserRow], accounts: &[AccountRow], ok: Option<&str>, error: Option<&str>) -> Markup {
    let role = |admin: bool| html! {
        label { "Role" select name="role" {
            option value="user" selected[!admin] { "User biasa (hanya baca)" }
            option value="admin" selected[admin] { "Admin (akses lengkap)" }
        } }
    };
    let access = |u: Option<&UserRow>| html! {
        fieldset {
            legend { "Mailbox yang boleh dilihat (admin selalu melihat semua)" }
            label.check { input type="checkbox" name="all" value="1" checked[u.is_some_and(|u| u.all)]; "Semua akun, termasuk yang ditambah nanti" }
            @for a in accounts {
                label.check { input type="checkbox" name="acc" value=(a.id) checked[u.is_some_and(|u| u.grants.contains(&a.id))];
                    (a.label) @if a.label != a.email { small { " " (a.email) } } }
            }
        }
    };
    page(me, "User", "users", html! {
        main.narrow {
            h1 { "User" }
            (notice(ok, error))
            section.card {
                h2 { "Tambah user" }
                form method="post" action="/users" {
                    (csrf(me))
                    label { "Username" input name="username" autocomplete="off" autocapitalize="none" required; }
                    label { "Password awal (minimal 10 karakter)" input type="password" name="password" autocomplete="new-password" minlength="10" required; }
                    (role(false)) (access(None))
                    button.primary { "Tambah user" }
                }
            }
            @for u in list {
                section.card {
                    h2 { (u.username) @if u.id == me.id { small { " (kamu)" } } }
                    p { (if u.admin { "Admin" } else { "User biasa" }) @if !u.active { " · " span.state.bad { "Nonaktif" } } }
                    details { summary { "Ubah role dan akses" }
                        form method="post" action=(format!("/users/{}", u.id)) {
                            (csrf(me)) (role(u.admin)) (access(Some(u)))
                            label.check { input type="checkbox" name="active" value="1" checked[u.active]; "Aktif (boleh login)" }
                            button.primary { "Simpan" }
                        }
                    }
                    details { summary { "Reset password" }
                        form method="post" action=(format!("/users/{}/password", u.id)) {
                            (csrf(me))
                            label { "Password baru" input type="password" name="password" autocomplete="new-password" minlength="10" required; }
                            button.primary { "Reset dan keluarkan dari semua perangkat" }
                        }
                    }
                    details { summary.danger { "Hapus" }
                        form method="post" action=(format!("/users/{}/delete", u.id)) { (csrf(me)) button.danger { "Ya, hapus " (u.username) } }
                    }
                }
            }
        }
    })
}

pub fn password(me: &Me, ok: Option<&str>, error: Option<&str>) -> Markup {
    page(me, "Ganti password", "password", html! {
        main.narrow {
            h1 { "Ganti password" }
            (notice(ok, error))
            form.card method="post" action="/password" {
                (csrf(me))
                label { "Password sekarang" input type="password" name="old" autocomplete="current-password" required; }
                label { "Password baru (minimal 10 karakter)" input type="password" name="new" autocomplete="new-password" minlength="10" required; }
                button.primary { "Simpan" }
            }
        }
    })
}
