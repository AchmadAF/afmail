use crate::web::{AccountRow, Me, Row, UserRow};
use maud::{DOCTYPE, Html as Markup, html};
use std::sync::LazyLock;

pub fn time(ts: i64) -> Markup {
    let t = chrono::DateTime::from_timestamp(ts, 0).unwrap_or_default();
    // Tampil UTC tanpa JavaScript; app.js mengubahnya ke waktu perangkat.
    html! { time datetime=(t.to_rfc3339()) { (t.format("%d-%m-%Y %H:%M")) " UTC" } }
}

/// Ikon garis dari Lucide (lisensi ISC).
fn icon(name: &str) -> Markup {
    let d = match name {
        "inbox" => "M22 12h-6l-2 3h-4l-2-3H2M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z",
        "at" => "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8",
        "users" => "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M9 3a4 4 0 1 0 0 8 4 4 0 0 0 0-8M22 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75",
        "key" => "M5 11h14a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2M7 11V7a5 5 0 0 1 10 0v4",
        "exit" => "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4M16 17l5-5-5-5M21 12H9",
        "search" => "M11 3a8 8 0 1 0 0 16 8 8 0 0 0 0-16M21 21l-4.3-4.3",
        "clip" => "m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48",
        "copy" => "M10 8h10a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H10a2 2 0 0 1-2-2V10a2 2 0 0 1 2-2M4 16a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2",
        "shuffle" => "m18 14 4 4-4 4M18 2l4 4-4 4M2 18h2a4 4 0 0 0 3.3-1.7l5.4-8.6A4 4 0 0 1 16 6h6M2 6h2a4 4 0 0 1 3.6 2.2M22 18h-6a4 4 0 0 1-3.3-1.8",
        "spam" => "M7.86 2h8.28L22 7.86v8.28L16.14 22H7.86L2 16.14V7.86zM12 8v4M12 16h.01",
        "back" => "m12 19-7-7 7-7M19 12H5",
        _ => "",
    };
    html! {
        svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"
            stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" { path d=(d) {} }
    }
}

fn orb(color: &str, name: &str) -> Markup {
    let initial = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string());
    html! { span class="orb" style=(format!("--c:{color}")) aria-hidden="true" { (initial.unwrap_or_else(|| "?".into())) } }
}
fn dot(color: &str) -> Markup {
    html! { span class="orb small" style=(format!("--c:{color}")) aria-hidden="true" {} }
}

/// URL dengan penanda isi, supaya cache browser atau CDN tidak menahan tampilan versi lama.
fn asset(name: &str) -> String {
    static VERSION: LazyLock<String> = LazyLock::new(|| {
        crate::auth::sha(concat!(include_str!("../static/app.css"), include_str!("../static/app.js"), include_str!("../static/icon.svg"), "png1"))[..10].to_string()
    });
    format!("/static/{name}?v={}", *VERSION)
}

pub fn manifest() -> String {
    let icon = |size: &str| {
        format!(r#"{{"src":"{}","sizes":"{size}x{size}","type":"image/png","purpose":"any maskable"}}"#, asset(&format!("icon-{size}.png")))
    };
    format!(
        r##"{{"id":"/","name":"afmail","short_name":"afmail","lang":"id","start_url":"/","scope":"/","display":"standalone","background_color":"#0b0c0f","theme_color":"#0b0c0f","icons":[{},{}]}}"##,
        icon("192"),
        icon("512")
    )
}

/// Tombol salin kode verifikasi; penyalinannya di app.js.
fn code(r: &Row) -> Markup {
    html! { @if !r.code.is_empty() {
        button type="button" class="btn btn-sm btn-glass code" data-copy=(r.code) aria-label=(format!("Salin kode {}", r.code)) {
            (icon("copy")) span { (r.code) }
        }
    } }
}

fn head(title: &str) -> Markup {
    html! {
        meta charset="utf-8";
        meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover";
        meta name="robots" content="noindex";
        meta name="color-scheme" content="dark";
        meta name="theme-color" content="#0b0c0f";
        title { (title) " · afmail" }
        link rel="icon" href=(asset("icon.svg"));
        // Kredensial disertakan supaya tetap terbaca bila situs dijaga login tambahan seperti Cloudflare Access.
        link rel="manifest" href="/manifest.webmanifest" crossorigin="use-credentials";
        link rel="apple-touch-icon" href=(asset("icon-192.png"));
        meta name="mobile-web-app-capable" content="yes";
        meta name="apple-mobile-web-app-capable" content="yes";
        meta name="apple-mobile-web-app-title" content="afmail";
        link rel="stylesheet" href=(asset("app.css"));
        script src=(asset("app.js")) defer {}
    }
}

fn field(label: &str, input: Markup) -> Markup {
    html! { label class="fieldset" { span class="fieldset-label text-sm" { (label) } (input) } }
}

fn dialog(id: &str, title: &str, body: Markup) -> Markup {
    html! {
        dialog id=(id) class="modal modal-bottom sm:modal-middle" aria-labelledby=(format!("{id}-t")) {
            div class="modal-box" {
                div class="mb-3 flex items-center justify-between gap-3" {
                    h2 id=(format!("{id}-t")) { (title) }
                    form method="dialog" { button class="btn btn-sm btn-glass" { "Tutup" } }
                }
                (body)
            }
            form method="dialog" class="modal-backdrop" { button { "Tutup" } }
        }
    }
}

/// Tombol pembuka dan dialog konfirmasi untuk tindakan yang tidak bisa dibatalkan.
fn confirm(me: &Me, id: &str, action: &str, title: &str, text: &str) -> Markup {
    html! {
        button type="button" class="btn btn-sm btn-glass text-error" data-open=(id) { "Hapus" }
        dialog id=(id) class="modal modal-bottom sm:modal-middle" aria-labelledby=(format!("{id}-t")) {
            div class="modal-box" {
                h2 id=(format!("{id}-t")) { (title) }
                p class="py-3" { (text) }
                div class="modal-action" {
                    form method="dialog" { button class="btn btn-glass" { "Batal" } }
                    form method="post" action=(action) { (csrf(me)) button class="btn btn-error" { "Ya, hapus" } }
                }
            }
            form method="dialog" class="modal-backdrop" { button { "Tutup" } }
        }
    }
}

pub fn login(error: Option<&str>) -> Markup {
    html! {
        (DOCTYPE) html lang="id" { head { (head("Masuk")) } body class="login grid place-items-center p-4" {
            main class="lg w-full max-w-sm p-8" {
                img src=(asset("icon.svg")) alt="" width="56" height="56" class="mb-4";
                h1 class="mb-5" { "Masuk ke afmail" }
                (notice(None, error))
                form method="post" action="/login" class="grid gap-1" {
                    (field("Username", html! { input class="input input-lg" name="username" autocomplete="username" autocapitalize="none" required autofocus; }))
                    (field("Password", html! { input class="input input-lg" type="password" name="password" autocomplete="current-password" required; }))
                    button class="btn btn-primary btn-lg mt-4" { "Masuk" }
                }
            }
        } }
    }
}

pub fn page(me: &Me, title: &str, tab: &str, body: Markup) -> Markup {
    let link = |href: &str, name: &str, key: &str, ic: &str| {
        html! { a href=(href) aria-current=[(tab == key).then_some("page")] { (icon(ic)) (name) } }
    };
    html! {
        (DOCTYPE) html lang="id" { head { (head(title)) } body {
            header class="lg float bar" {
                a href="/" class="flex items-center gap-2 text-lg font-bold tracking-tight" {
                    img src=(asset("icon.svg")) alt="" width="26" height="26"; "afmail"
                }
                nav class="tabs-glass" aria-label="Menu utama" {
                    (link("/", "Inbox", "inbox", "inbox"))
                    (link("/generator", "Generator", "generator", "shuffle"))
                    @if me.admin { (link("/accounts", "Akun", "accounts", "at")) (link("/users", "User", "users", "users")) }
                    (link("/password", "Password", "password", "key"))
                }
                form method="post" action="/logout" class="ml-auto" { (csrf(me))
                    button class="btn btn-glass" title=(format!("Keluar dari {}", me.username)) { (icon("exit")) "Keluar" }
                }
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
        @if let Some(m) = ok { p class="alert alert-success" role="status" { (m) } }
        @if let Some(m) = error { p class="alert alert-error" role="alert" { (m) } }
    }
}

pub fn message(me: &Me, title: &str, text: &str) -> Markup {
    page(me, title, "", html! { main class="narrow" { div class="lg panel grid gap-3" {
        h1 { (title) } p { (text) } p { a class="btn btn-primary" href="/" { "Kembali ke inbox" } }
    } } })
}

fn status(a: &AccountRow) -> (&'static str, &'static str) {
    if a.paused {
        return ("status-neutral", "Dijeda");
    }
    match a.status.as_str() {
        "ok" => ("status-success", "Tersambung"),
        "syncing" => ("status-warning", "Menyinkronkan"),
        "auth" => ("status-error", "Login ditolak"),
        "error" => ("status-error", "Gangguan, mencoba lagi"),
        _ => ("status-warning", "Menunggu giliran"),
    }
}

pub struct Inbox<'a> {
    pub accounts: &'a [AccountRow],
    pub rows: &'a [Row],
    pub acc: Option<i64>,
    pub spam: bool,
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
    let qs = |spam: bool, acc: Option<i64>| {
        let mut s = String::from("/?");
        if spam {
            s += "spam=1&";
        }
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
        div class="layout" {
            aside class="lg side" data-live="side" aria-label="Mailbox" {
                a class="box" href=(qs(false, None)) aria-current=[(!v.spam && v.acc.is_none()).then_some("true")] {
                    (icon("inbox")) span class="name font-semibold" { span { "Semua" } }
                    @if unread > 0 { span class="badge badge-primary badge-sm" { (unread) } }
                }
                @for a in v.accounts {
                    @let (class, text) = status(a);
                    a class="box" href=(qs(v.spam, Some(a.id))) title=(format!("{} · {text}", a.email)) aria-current=[(v.acc == Some(a.id)).then_some("true")] {
                        (dot(&a.color))
                        span class="name" { span { (a.label) } @if class != "status-success" { small class="muted" { (text) } } }
                        @if a.unread > 0 { span class="badge badge-sm" { (a.unread) } }
                    }
                }
                @if !v.accounts.is_empty() {
                    a class="box" href=(qs(true, None)) aria-current=[v.spam.then_some("true")] {
                        (icon("spam")) span class="name" { span { "Spam" } }
                    }
                }
            }
            main class="grid gap-4 min-w-0" {
                form class="flex gap-2" method="get" action="/" role="search" {
                    @if v.spam { input type="hidden" name="spam" value="1"; }
                    @if let Some(a) = v.acc { input type="hidden" name="acc" value=(a); }
                    label class="lg input input-lg" { (icon("search"))
                        input type="search" name="q" value=(v.q) placeholder=(if v.spam { "Cari di Spam" } else { "Cari pengirim, subjek, atau isi" }) aria-label="Cari email";
                    }
                    button class="btn btn-primary btn-lg" { "Cari" }
                }
                div data-live=[(!v.paged).then_some("list")] {
                    @if v.rows.is_empty() {
                        div class="lg grid justify-items-center gap-3 px-6 py-16 text-center" {
                            @if v.accounts.is_empty() {
                                @if me.admin { p { "Belum ada akun Gmail." } a class="btn btn-primary" href="/accounts" { "Tambah akun" } }
                                @else { p { "Kamu belum diberi akses ke mailbox mana pun. Hubungi admin." } }
                            } @else if !v.q.is_empty() { p { "Tidak ada email yang cocok." } }
                            @else if v.spam { p { "Tidak ada email spam." } } @else { p { "Belum ada email." } }
                        }
                    } @else {
                        ul class="lg mails" { @for r in v.rows {
                            @let name = if r.from_name.is_empty() { &r.from_addr } else { &r.from_name };
                            li.unread[r.unread] { a href=(format!("/m/{}", r.id)) {
                                (orb(&r.color, name))
                                span class="from" { (name) }
                                span class="what" {
                                    @if r.unread { span class="sr-only" { "Belum dibaca. " } }
                                    span class="subject" { (if r.subject.is_empty() { "(tanpa subjek)" } else { &r.subject }) }
                                    span class="preview" { (r.preview) }
                                }
                                @if r.attachments { span class="clip" title="Ada lampiran" { (icon("clip")) span class="sr-only" { "Ada lampiran" } } }
                                span class="label" { (r.label) }
                                (time(r.date))
                            } (code(r)) }
                        } }
                    }
                    @if let Some(n) = &v.next {
                        @let base = qs(v.spam, v.acc);
                        p class="mt-4 text-center" { a class="btn btn-glass" href=(format!("{base}{}before={n}", if base.contains('?') { "&" } else { "?" })) { "Email lebih lama" } }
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
        main class="reading" {
            section class="lg panel grid gap-3" {
                div class="flex flex-wrap items-center gap-2" {
                    a class="btn btn-sm btn-glass" href=(if r.spam { "/?spam=1" } else { "/" }) { (icon("back")) (if r.spam { "Spam" } else { "Inbox" }) }
                    (code(r))
                }
                h1 { (subject) }
                div class="flex gap-4" {
                    (orb(&r.color, if r.from_name.is_empty() { &r.from_addr } else { &r.from_name }))
                    dl class="meta min-w-0" {
                        dt class="muted" { "Dari" } dd { b { (r.from_name) } " " (r.from_addr) }
                        dt class="muted" { "Kepada" } dd { (v.to) }
                        dt class="muted" { "Mailbox" } dd { (r.label) }
                        dt class="muted" { "Waktu" } dd { (time(r.date)) }
                    }
                }
                @if !v.files.is_empty() { ul class="flex flex-wrap gap-2" { @for f in v.files {
                    li class="max-w-full" { a class="btn btn-sm btn-glass max-w-full" href=(format!("/m/{}/a/{}", r.id, f.index)) download {
                        (icon("clip")) span class="truncate" { (f.name) } span class="muted" { (size(f.size)) }
                    } }
                } } }
            }
            div class="lg paper" {
                iframe title="Isi email" sandbox="allow-popups allow-popups-to-escape-sandbox" referrerpolicy="no-referrer"
                    src=(format!("/m/{}/body", r.id)) {}
            }
        }
    })
}

pub fn accounts(me: &Me, list: &[AccountRow], ok: Option<&str>, error: Option<&str>, email: &str, temporary: bool) -> Markup {
    // `email` terisi berarti tambah akun gagal: dialognya dibuka lagi beserta pesan errornya.
    let retry = error.is_some() && !email.is_empty();
    page(me, "Akun Gmail", "accounts", html! {
        main class="narrow wide" {
            div class="flex items-center justify-between gap-3" {
                h1 { "Akun Gmail" }
                button type="button" class="btn btn-primary" data-open="add-account" { "Tambah akun" }
            }
            (notice(ok, error.filter(|_| !retry)))
            @if temporary {
                p class="alert alert-error" role="alert" {
                    "Data belum permanen: semua akun, user, dan email akan hilang saat deploy berikutnya. Pakai docker-compose.yml "
                    "dari repo afmail, atau pasang volume bernama afmail-data di /data."
                }
            }
            div class="contents" data-autoopen=[retry.then_some("add-account")] { (dialog("add-account", "Tambah akun", html! {
                (notice(None, error.filter(|_| retry)))
                p class="muted my-2 text-sm" { "Aktifkan Verifikasi 2 Langkah di akun Google, lalu buat App Password di "
                    a class="link" href="https://myaccount.google.com/apppasswords" target="_blank" rel="noopener noreferrer" { "myaccount.google.com/apppasswords" } "." }
                form class="grid gap-1" method="post" action="/accounts" {
                    (csrf(me))
                    (field("Alamat Gmail", html! { input class="input" type="email" name="email" value=(email) autocomplete="off" required; }))
                    (field("App Password (16 huruf)", html! { input class="input" type="password" name="secret" autocomplete="new-password" required; }))
                    (field("Label (opsional)", html! { input class="input" name="label" maxlength="40"; }))
                    button class="btn btn-primary mt-2" { "Tes login dan tambah" }
                }
            })) }
            @if list.is_empty() {
                div class="lg px-6 py-14 text-center" { p { "Belum ada akun Gmail." } }
            } @else { div class="lg" { div class="overflow-x-auto p-2" {
                table class="table whitespace-nowrap" {
                    thead { tr { th { "Akun" } th { "Status" } th { "Terakhir sinkron" } th class="text-right" { "Aksi" } } }
                    tbody { @for a in list {
                        @let (class, text) = status(a);
                        tr {
                            td { div class="flex items-center gap-3" { (dot(&a.color)) div {
                                div class="font-semibold" { (a.label) }
                                @if a.label != a.email { div class="muted text-xs" { (a.email) } }
                            } } }
                            td data-live=(format!("acc-{}", a.id)) {
                                span class="inline-flex items-center gap-2" { span class=(format!("status {class}")) aria-hidden="true" {} (text) }
                                @if !a.paused && !a.error.is_empty() { p class="mt-1 w-64 whitespace-normal break-words text-xs text-error" { (a.error) } }
                            }
                            td class="muted" data-live=(format!("sync-{}", a.id)) { @if let Some(t) = a.synced { (time(t)) } @else { "Belum pernah" } }
                            td {
                                div class="flex justify-end gap-2" {
                                    button type="button" class="btn btn-sm btn-glass" data-open=(format!("edit-{}", a.id)) { "Ubah" }
                                    @if !a.paused { form method="post" action=(format!("/accounts/{}/pause", a.id)) {
                                        (csrf(me)) input type="hidden" name="paused" value="0"; button class="btn btn-sm btn-glass" { "Sambungkan ulang" }
                                    } }
                                    form method="post" action=(format!("/accounts/{}/pause", a.id)) {
                                        (csrf(me))
                                        input type="hidden" name="paused" value=(if a.paused { "0" } else { "1" });
                                        button class="btn btn-sm btn-glass" { (if a.paused { "Lanjutkan" } else { "Jeda" }) }
                                    }
                                    (confirm(me, &format!("del-{}", a.id), &format!("/accounts/{}/delete", a.id), &format!("Hapus {}?", a.email),
                                        "App Password dan salinan email akun ini dihapus dari server. Email di Gmail tidak berubah. Setelah itu, cabut juga App Password-nya di akun Google."))
                                }
                                (dialog(&format!("edit-{}", a.id), &format!("Ubah {}", a.label), html! {
                                    form class="grid gap-1" method="post" action=(format!("/accounts/{}", a.id)) {
                                        (csrf(me))
                                        (field("Label", html! { input class="input" name="label" value=(a.label) maxlength="40"; }))
                                        (field("Warna", html! { input class="input" type="color" name="color" value=(a.color); }))
                                        (field("App Password baru (kosongkan bila tidak diganti)", html! { input class="input" type="password" name="secret" autocomplete="new-password"; }))
                                        button class="btn btn-primary mt-2" { "Simpan" }
                                    }
                                }))
                            }
                        }
                    } }
                }
            } } }
        }
    })
}

pub fn users(me: &Me, list: &[UserRow], accounts: &[AccountRow], ok: Option<&str>, error: Option<&str>) -> Markup {
    let role = |admin: bool| field("Role", html! { select class="select" name="role" {
        option value="user" selected[!admin] { "User biasa (hanya baca)" }
        option value="admin" selected[admin] { "Admin (akses lengkap)" }
    } });
    let access = |u: Option<&UserRow>| html! {
        fieldset class="fieldset text-sm" {
            legend class="fieldset-legend" { "Mailbox yang boleh dilihat (admin selalu melihat semua)" }
            label class="flex items-center gap-3 py-1" { input class="toggle toggle-primary" type="checkbox" name="all" value="1" checked[u.is_some_and(|u| u.all)]; "Semua akun, termasuk yang ditambah nanti" }
            @for a in accounts {
                label class="flex items-center gap-3 py-1" { input class="checkbox checkbox-primary" type="checkbox" name="acc" value=(a.id) checked[u.is_some_and(|u| u.grants.contains(&a.id))];
                    (dot(&a.color)) span class="min-w-0 break-words" { (a.label) @if a.label != a.email { span class="muted" { " " (a.email) } } } }
            }
        }
    };
    let mailboxes = |u: &UserRow| -> String {
        if u.admin || u.all {
            return "Semua".into();
        }
        let names: Vec<&str> = accounts.iter().filter(|a| u.grants.contains(&a.id)).map(|a| a.label.as_str()).collect();
        match names.len() {
            0 => "Belum ada".into(),
            1..=2 => names.join(", "),
            n => format!("{}, +{} lagi", names[..2].join(", "), n - 2),
        }
    };
    page(me, "User", "users", html! {
        main class="narrow wide" {
            div class="flex items-center justify-between gap-3" {
                h1 { "User" }
                button type="button" class="btn btn-primary" data-open="add-user" { "Tambah user" }
            }
            (notice(ok, error))
            (dialog("add-user", "Tambah user", html! {
                form class="grid gap-1" method="post" action="/users" {
                    (csrf(me))
                    (field("Username", html! { input class="input" name="username" autocomplete="off" autocapitalize="none" required; }))
                    (field("Password awal (minimal 10 karakter)", html! { input class="input" type="password" name="password" autocomplete="new-password" minlength="10" required; }))
                    (role(false)) (access(None))
                    button class="btn btn-primary mt-2" { "Tambah user" }
                }
            }))
            div class="lg" { div class="overflow-x-auto p-2" {
                table class="table whitespace-nowrap" {
                    thead { tr { th { "User" } th { "Role" } th { "Mailbox" } th { "Status" } th class="text-right" { "Aksi" } } }
                    tbody { @for u in list { tr id=(format!("user-{}", u.username)) {
                        td class="font-semibold" { (u.username) @if u.id == me.id { span class="muted font-normal" { " (kamu)" } } }
                        td { (if u.admin { "Admin" } else { "User biasa" }) }
                        td { (mailboxes(u)) }
                        td { span class="inline-flex items-center gap-2" {
                            span class=(if u.active { "status status-success" } else { "status status-error" }) aria-hidden="true" {}
                            (if u.active { "Aktif" } else { "Nonaktif" })
                        } }
                        td {
                            div class="flex justify-end gap-2" {
                                button type="button" class="btn btn-sm btn-glass" data-open=(format!("edit-{}", u.id)) { "Ubah" }
                                button type="button" class="btn btn-sm btn-glass" data-open=(format!("pass-{}", u.id)) { "Reset password" }
                                (confirm(me, &format!("del-{}", u.id), &format!("/users/{}/delete", u.id), &format!("Hapus user {}?", u.username),
                                    "User ini langsung keluar dari semua perangkat dan tidak bisa login lagi."))
                            }
                            (dialog(&format!("edit-{}", u.id), &format!("Ubah {}", u.username), html! {
                                form class="grid gap-1" method="post" action=(format!("/users/{}", u.id)) {
                                    (csrf(me)) (role(u.admin)) (access(Some(u)))
                                    label class="flex items-center gap-3 py-1 text-sm" { input class="toggle toggle-success" type="checkbox" name="active" value="1" checked[u.active]; "Aktif (boleh login)" }
                                    button class="btn btn-primary mt-2" { "Simpan" }
                                }
                            }))
                            (dialog(&format!("pass-{}", u.id), &format!("Reset password {}", u.username), html! {
                                form class="grid gap-1" method="post" action=(format!("/users/{}/password", u.id)) {
                                    (csrf(me))
                                    p class="muted text-sm" { "User ini akan keluar dari semua perangkat." }
                                    (field("Password baru (minimal 10 karakter)", html! { input class="input" type="password" name="password" autocomplete="new-password" minlength="10" required; }))
                                    button class="btn btn-primary mt-2" { "Reset password" }
                                }
                            }))
                        }
                    } } }
                }
            } }
        }
    })
}

pub fn password(me: &Me, ok: Option<&str>, error: Option<&str>) -> Markup {
    page(me, "Ganti password", "password", html! {
        main class="narrow" {
            h1 { "Ganti password" }
            (notice(ok, error))
            section class="lg panel" { form method="post" action="/password" {
                (csrf(me))
                (field("Password sekarang", html! { input class="input" type="password" name="old" autocomplete="current-password" required; }))
                (field("Password baru (minimal 10 karakter)", html! { input class="input" type="password" name="new" autocomplete="new-password" minlength="10" required; }))
                div class="mt-2" { button class="btn btn-primary" { "Simpan" } }
            } }
        }
    })
}

pub struct Generator<'a> {
    pub accounts: &'a [AccountRow],
    pub acc: Option<i64>,
    pub plus: bool,
    pub tag: &'a str,
    pub n: usize,
    pub email: Option<&'a str>,
    pub made: Option<&'a [String]>,
}

pub fn generator(me: &Me, v: Generator) -> Markup {
    page(me, "Generator", "generator", html! {
        main class="narrow" {
            h1 { "Generator alamat" }
            @if v.accounts.is_empty() {
                div class="lg px-6 py-14 text-center" { p { "Belum ada akun Gmail yang bisa dipakai." } }
            } @else {
                form class="lg panel generator" method="get" action="/generator" {
                    (field("Akun Gmail", html! { select class="select" name="acc" {
                        @for a in v.accounts { option value=(a.id) selected[v.acc == Some(a.id)] {
                            (a.email) @if a.label != a.email { " (" (a.label) ")" }
                        } }
                    } }))
                    fieldset class="choices" {
                        legend class="sr-only" { "Jenis" }
                        label { input class="radio" type="radio" name="mode" value="dot" checked[!v.plus];
                            span { b { "Dot trick" } small class="muted" { "bu.di@gmail.com" } } }
                        label { input class="radio" type="radio" name="mode" value="plus" checked[v.plus];
                            span { b { "Plus trick" } small class="muted" { "budi+toko@gmail.com" } } }
                    }
                    div class="tag" { (field("Kata setelah tanda plus (kosongkan untuk acak)", html! {
                        input class="input" name="tag" value=(v.tag) maxlength="24" autocomplete="off" autocapitalize="none" placeholder="toko";
                    })) }
                    (field("Jumlah (maksimal 100)", html! { input class="input" type="number" name="n" min="1" max="100" value=(v.n) required; }))
                    div class="mt-2" { button class="btn btn-primary" { "Generate" } }
                }
            }
            @if let (Some(made), Some(email)) = (v.made, v.email) {
                section class="lg panel grid gap-3" aria-label="Hasil" {
                    @if made.is_empty() {
                        p { @if crate::alias::dots_work(email) { "Nama alamat ini terlalu pendek untuk diberi titik. Pakai plus trick." }
                            @else { "Dot trick hanya berlaku untuk alamat @gmail.com. Pakai plus trick untuk " (email) "." } }
                    } @else {
                        div class="flex flex-wrap items-center justify-between gap-3" {
                            div { h2 { (made.len()) " alamat" } p class="muted text-sm" { "Semua email ke alamat ini masuk ke " (email) "." } }
                            button type="button" class="btn btn-sm btn-glass" data-copy=(made.join("\n")) { (icon("copy")) span { "Salin semua" } }
                        }
                        @if !v.plus && made.len() < v.n {
                            p class="muted text-sm" { "Alamat ini hanya punya " (crate::alias::dot_total(email)) " variasi titik." }
                        }
                        ul class="made" { @for a in made { li {
                            button type="button" data-copy=(a) aria-label=(format!("Salin {a}")) { span { (a) } (icon("copy")) }
                        } } }
                    }
                }
            }
        }
    })
}
