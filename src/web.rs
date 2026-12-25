use crate::{
    App, Error, alias, auth, db, mail, sync,
    views::{self, Inbox, Reading},
};
use axum::{
    Router,
    extract::{ConnectInfo, DefaultBodyLimit, Form, FromRequestParts, Path, Query, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{
        Html, IntoResponse, Redirect, Response,
        sse::{Event, Sse},
    },
    routing::{get, post},
};
use maud::Html as Markup;
use rusqlite::{Connection, OptionalExtension, params_from_iter, types::Value};
use std::{
    collections::HashSet,
    convert::Infallible,
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::sync::broadcast::error::RecvError;

const SESSION_SECS: i64 = 14 * 24 * 3600;
const PAGE: usize = 50;

pub enum Fail {
    Login,
    Page(StatusCode, &'static str),
    Internal(Error),
}
impl<E: Into<Error>> From<E> for Fail {
    fn from(e: E) -> Self {
        Fail::Internal(e.into())
    }
}
impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let (code, text) = match self {
            Fail::Login => return Redirect::to("/login").into_response(),
            Fail::Page(c, t) => (c, t),
            Fail::Internal(e) => {
                eprintln!("kesalahan: {e}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Terjadi kesalahan di server.")
            }
        };
        (code, text).into_response()
    }
}
type Res<T = Response> = Result<T, Fail>;
const NOT_FOUND: Fail = Fail::Page(StatusCode::NOT_FOUND, "Tidak ditemukan.");

fn show(m: Markup) -> Response {
    Html(m.into_string()).into_response()
}

pub struct Me {
    pub id: i64,
    pub username: String,
    pub admin: bool,
    pub csrf: String,
    all: bool,
    token: String,
}

impl Me {
    fn sees_all(&self) -> bool {
        self.admin || self.all
    }
    /// Syarat SQL yang membatasi `col` ke mailbox yang boleh dilihat. Dipakai semua query email.
    fn scope(&self, col: &str) -> String {
        if self.sees_all() {
            "1".into()
        } else {
            format!("{col} IN (SELECT account_id FROM grants WHERE user_id={})", self.id)
        }
    }
}

fn cookie_name(app: &App) -> &'static str {
    if app.cfg.secure { "__Host-afmail" } else { "afmail" }
}
fn set_cookie(app: &App, value: &str, age: i64) -> String {
    let secure = if app.cfg.secure { "; Secure" } else { "" };
    format!("{}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={age}{secure}", cookie_name(app))
}

async fn load_me(app: &App, token: String) -> Res<Option<Me>> {
    Ok(app
        .db
        .call(move |c| {
            Ok(c.query_row(
                "SELECT u.id,u.username,u.admin,u.all_accounts,s.csrf FROM sessions s JOIN users u ON u.id=s.user_id
                 WHERE s.token_hash=? AND s.expires>? AND u.active=1",
                (&token, db::now()),
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?
            .map(|(id, username, admin, all, csrf)| Me { id, username, admin, all, csrf, token }))
        })
        .await?)
}

impl FromRequestParts<App> for Me {
    type Rejection = Fail;
    async fn from_request_parts(p: &mut Parts, app: &App) -> Result<Self, Fail> {
        let token = p
            .headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|kv| kv.trim().split_once('='))
            .find(|(k, _)| *k == cookie_name(app))
            .map(|(_, v)| auth::sha(v));
        load_me(app, token.ok_or(Fail::Login)?).await?.ok_or(Fail::Login)
    }
}

/// Handler yang menerima `Admin` tidak bisa dijalankan user biasa.
struct Admin(Me);
impl FromRequestParts<App> for Admin {
    type Rejection = Response;
    async fn from_request_parts(p: &mut Parts, app: &App) -> Result<Self, Response> {
        let me = Me::from_request_parts(p, app).await.map_err(IntoResponse::into_response)?;
        if me.admin {
            Ok(Self(me))
        } else {
            let page = views::message(&me, "Tidak diizinkan", "Halaman ini hanya untuk admin.");
            Err((StatusCode::FORBIDDEN, show(page)).into_response())
        }
    }
}

struct Fields(Vec<(String, String)>);
impl Fields {
    fn get(&self, k: &str) -> &str {
        self.0.iter().find(|(n, _)| n == k).map_or("", |(_, v)| v)
    }
    fn ids(&self, k: &str) -> Vec<i64> {
        self.0.iter().filter(|(n, _)| n == k).filter_map(|(_, v)| v.parse().ok()).collect()
    }
}
fn checked(me: &Me, Form(f): Form<Vec<(String, String)>>) -> Res<Fields> {
    let f = Fields(f);
    // Token acak 256-bit per sesi.
    if auth::sha(f.get("csrf")) == auth::sha(&me.csrf) {
        Ok(f)
    } else {
        Err(Fail::Page(StatusCode::FORBIDDEN, "Formulir kedaluwarsa. Muat ulang halaman."))
    }
}
type Body = Form<Vec<(String, String)>>;

async fn guard(State(app): State<App>, req: Request, next: Next) -> Response {
    let h = req.headers();
    if req.method() == Method::POST {
        let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok());
        let ok = match (get("sec-fetch-site"), get("origin"), get("host")) {
            (Some(s), _, _) => s == "same-origin",
            (_, Some(o), Some(host)) => o.split_once("://").is_some_and(|(_, o)| o == host),
            _ => false,
        };
        if !ok {
            return (StatusCode::FORBIDDEN, "Permintaan dari situs lain ditolak.").into_response();
        }
    }
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    let mut set = |k: HeaderName, v: &'static str| {
        h.entry(k).or_insert(HeaderValue::from_static(v));
    };
    set(
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; style-src 'self' 'unsafe-inline'; script-src 'self'; img-src 'self'; connect-src 'self'; \
         frame-src 'self'; manifest-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
    );
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    // Bukan no-referrer: itu membuat header Origin menjadi null pada POST.
    set(header::REFERRER_POLICY, "same-origin");
    set(header::CACHE_CONTROL, "no-store");
    if app.cfg.secure {
        set(header::STRICT_TRANSPORT_SECURITY, "max-age=31536000");
    }
    r
}

pub fn router(app: App) -> Router {
    // URL-nya memuat penanda isi (views::asset), jadi aman disimpan browser selamanya.
    let asset = |mime: &'static str, body: &'static [u8]| {
        get(move || async move { ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "public, max-age=31536000, immutable")], body) })
    };
    Router::new()
        .route("/", get(inbox))
        .route("/m/{id}", get(read))
        .route("/m/{id}/body", get(body))
        .route("/m/{id}/a/{n}", get(attachment))
        .route("/events", get(events))
        .route("/generator", get(generator))
        .route("/login", get(login_form).post(login))
        .route("/logout", post(logout))
        .route("/password", get(password_form).post(password))
        .route("/accounts", get(accounts).post(account_add))
        .route("/accounts/{id}", post(account_edit))
        .route("/accounts/{id}/pause", post(account_pause))
        .route("/accounts/{id}/delete", post(account_delete))
        .route("/users", get(users).post(user_add))
        .route("/users/{id}", post(user_edit))
        .route("/users/{id}/password", post(user_password))
        .route("/users/{id}/delete", post(user_delete))
        .route("/health", get(health))
        .route("/static/app.css", asset("text/css; charset=utf-8", include_bytes!("../static/app.css")))
        .route("/static/app.js", asset("text/javascript; charset=utf-8", include_bytes!("../static/app.js")))
        .route("/static/icon.svg", asset("image/svg+xml", include_bytes!("../static/icon.svg")))
        .route("/static/icon-192.png", asset("image/png", include_bytes!("../static/icon-192.png")))
        .route("/static/icon-512.png", asset("image/png", include_bytes!("../static/icon-512.png")))
        .route("/manifest.webmanifest", get(manifest))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

/// Membuat afmail bisa dipasang di layar utama HP.
async fn manifest() -> Response {
    ([(header::CONTENT_TYPE, "application/manifest+json"), (header::CACHE_CONTROL, "no-cache")], views::manifest())
        .into_response()
}

async fn health(State(app): State<App>) -> Res<&'static str> {
    app.db.call(|c| Ok(c.query_row("SELECT 1", [], |_| Ok(()))?)).await?;
    Ok("ok")
}

// ---------- sesi ----------

fn client_ip(h: &HeaderMap, peer: IpAddr) -> String {
    let private = match peer.to_canonical() {
        IpAddr::V4(a) => a.is_private() || a.is_loopback(),
        IpAddr::V6(a) => a.is_loopback() || a.is_unique_local(),
    };
    // Entri terakhir ditulis Traefik sendiri; entri sebelumnya bisa dipalsukan klien.
    let forwarded = h
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .and_then(|v| v.trim().parse::<IpAddr>().ok());
    forwarded.filter(|_| private).unwrap_or(peer).to_string()
}

async fn new_session(app: &App, user: i64) -> Res<String> {
    let (token, csrf) = (auth::token(), auth::token());
    let hash = auth::sha(&token);
    app.db
        .call(move |c| {
            c.execute("DELETE FROM sessions WHERE expires<=?", [db::now()])?;
            c.execute("INSERT INTO sessions VALUES(?,?,?,?)", (hash, user, csrf, db::now() + SESSION_SECS))?;
            Ok(())
        })
        .await?;
    Ok(set_cookie(app, &token, SESSION_SECS))
}

async fn login_form() -> Response {
    show(views::login(None))
}

async fn login(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(f): Body,
) -> Res {
    let f = Fields(f);
    let name: String = f.get("username").trim().to_lowercase().chars().take(64).collect();
    let ip = client_ip(&headers, peer.ip());
    let keys = [(format!("p:{ip}:{name}"), 5), (format!("i:{ip}"), 30), (format!("u:{name}"), 100)];
    if !app.limiter.hit(&keys) {
        let page = views::login(Some("Terlalu banyak percobaan. Coba lagi dalam 15 menit."));
        return Ok((StatusCode::TOO_MANY_REQUESTS, show(page)).into_response());
    }
    let pass = f.get("password").to_string();
    let found: Option<(i64, String)> = app
        .db
        .call(move |c| {
            Ok(c.query_row("SELECT id,pass_hash FROM users WHERE username=? AND active=1", [name], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?)
        })
        .await?;
    let id = found.as_ref().map(|f| f.0);
    let ok = pass.len() <= 256 && auth::verify_password(pass, found.map(|f| f.1)).await?;
    let Some(id) = id.filter(|_| ok) else {
        return Ok((StatusCode::UNAUTHORIZED, show(views::login(Some("Username atau password salah.")))).into_response());
    };
    app.limiter.clear(&keys);
    let cookie = new_session(&app, id).await?;
    Ok(([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response())
}

async fn logout(State(app): State<App>, me: Me, form: Body) -> Res {
    checked(&me, form)?;
    app.db.call(move |c| Ok(c.execute("DELETE FROM sessions WHERE token_hash=?", [me.token])?)).await?;
    Ok(([(header::SET_COOKIE, set_cookie(&app, "", 0))], Redirect::to("/login")).into_response())
}

async fn password_form(me: Me, Query(n): Query<Note>) -> Response {
    show(views::password(&me, n.text(), None))
}

async fn password(State(app): State<App>, me: Me, form: Body) -> Res {
    let f = checked(&me, form)?;
    let uid = me.id;
    let fail = |e: &str| Ok(show(views::password(&me, None, Some(e))));
    if let Err(e) = auth::valid_password(f.get("new")) {
        return fail(&e);
    }
    let key = [(format!("c:{uid}"), 5)];
    if !app.limiter.hit(&key) {
        return fail("Terlalu banyak percobaan. Coba lagi dalam 15 menit.");
    }
    let stored = app
        .db
        .call(move |c| Ok(c.query_row("SELECT pass_hash FROM users WHERE id=?", [uid], |r| r.get::<_, String>(0))?))
        .await?;
    if !auth::verify_password(f.get("old").into(), Some(stored)).await? {
        return fail("Password sekarang salah.");
    }
    app.limiter.clear(&key);
    save_password(&app, uid, f.get("new").into()).await?;
    let cookie = new_session(&app, uid).await?;
    Ok(([(header::SET_COOKIE, cookie)], Redirect::to("/password?ok=saved")).into_response())
}

/// Mengganti password sekaligus memutus semua sesi user itu.
async fn save_password(app: &App, uid: i64, pass: String) -> Res<()> {
    let hash = auth::hash_password(pass).await?;
    let n = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let n = tx.execute("UPDATE users SET pass_hash=? WHERE id=?", (hash, uid))?;
            tx.execute("DELETE FROM sessions WHERE user_id=?", [uid])?;
            tx.commit()?;
            Ok(n)
        })
        .await?;
    if n == 0 { Err(NOT_FOUND) } else { Ok(()) }
}

#[derive(serde::Deserialize)]
struct Note {
    ok: Option<String>,
}
impl Note {
    // Kode, bukan teks bebas, supaya tautan tidak bisa menampilkan pesan buatan orang lain.
    fn text(&self) -> Option<&'static str> {
        Some(match self.ok.as_deref()? {
            "added" => "Berhasil ditambahkan.",
            "saved" => "Perubahan disimpan.",
            "deleted" => "Berhasil dihapus.",
            _ => return None,
        })
    }
}

// ---------- email ----------

pub struct Row {
    pub id: i64,
    pub date: i64,
    pub from_name: String,
    pub from_addr: String,
    pub subject: String,
    pub preview: String,
    pub attachments: bool,
    pub unread: bool,
    pub label: String,
    pub color: String,
    pub spam: bool,
    /// Kode verifikasi; hanya untuk email 24 jam terakhir.
    pub code: String,
}
const ROW: &str = "SELECT m.id,m.date,m.from_name,m.from_addr,m.subject,m.preview,m.attachments,
  m.seen=0 AND NOT EXISTS(SELECT 1 FROM reads r WHERE r.user_id=?1 AND r.message_id=m.id),a.label,a.color,m.uid<0,
  CASE WHEN m.date>unixepoch()-86400 THEN m.code ELSE '' END
  FROM messages m JOIN accounts a ON a.id=m.account_id";
fn row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get(0)?,
        date: r.get(1)?,
        from_name: r.get(2)?,
        from_addr: r.get(3)?,
        subject: r.get(4)?,
        preview: r.get(5)?,
        attachments: r.get(6)?,
        unread: r.get(7)?,
        label: r.get(8)?,
        color: r.get(9)?,
        spam: r.get(10)?,
        code: r.get(11)?,
    })
}

/// Tiap kata menjadi awalan kata yang dikutip, jadi sintaks FTS5 dari user tidak berlaku.
fn fts_query(q: &str) -> String {
    q.split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .take(12)
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(serde::Deserialize)]
struct InboxQuery {
    acc: Option<String>,
    q: Option<String>,
    before: Option<String>,
    spam: Option<String>,
}

async fn inbox(State(app): State<App>, me: Me, Query(p): Query<InboxQuery>) -> Res {
    let q: String = p.q.unwrap_or_default().trim().chars().take(200).collect();
    let acc = p.acc.and_then(|a| a.parse::<i64>().ok());
    let before = p.before.and_then(|b| {
        let (d, i) = b.split_once('-')?;
        Some((d.parse::<i64>().ok()?, i.parse::<i64>().ok()?))
    });
    let spam = p.spam.is_some();
    let folder = if spam { "m.uid<0" } else { "m.uid>0" };
    let mut sql = format!("{ROW} WHERE {folder} AND {}", me.scope("m.account_id"));
    let mut args = vec![Value::from(me.id)];
    if let Some(a) = acc {
        args.push(a.into());
        sql += &format!(" AND m.account_id=?{}", args.len());
    }
    if !q.is_empty() {
        let f = fts_query(&q);
        if f.is_empty() {
            sql += " AND 0";
        } else {
            args.push(f.into());
            sql += &format!(" AND m.id IN (SELECT rowid FROM fts WHERE fts MATCH ?{})", args.len());
        }
    }
    if let Some((d, i)) = before {
        args.push(d.into());
        args.push(i.into());
        sql += &format!(" AND (m.date,m.id)<(?{},?{})", args.len() - 1, args.len());
    }
    sql += &format!(" ORDER BY m.date DESC,m.id DESC LIMIT {}", PAGE + 1);
    let (uid, scope) = (me.id, me.scope("a.id"));
    let (accounts, mut rows) = app
        .db
        .call(move |c| {
            let rows = c.prepare(&sql)?.query_map(params_from_iter(args), row)?.collect::<Result<Vec<_>, _>>()?;
            Ok((list_accounts(c, uid, &scope)?, rows))
        })
        .await?;
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    let next = rows.last().filter(|_| more).map(|r| format!("{}-{}", r.date, r.id));
    Ok(show(views::inbox(
        &me,
        Inbox { accounts: &accounts, rows: &rows, acc, spam, q: &q, paged: before.is_some(), next },
    )))
}

/// Satu-satunya jalan membuka isi email; hak akses mailbox selalu ikut diperiksa.
async fn load_raw(app: &App, me: &Me, id: i64) -> Res<Vec<u8>> {
    let sql = format!(
        "SELECT r.raw FROM raws r JOIN messages m ON m.id=r.message_id WHERE m.id=? AND {}",
        me.scope("m.account_id")
    );
    app.db.call(move |c| Ok(c.query_row(&sql, [id], |r| r.get(0)).optional()?)).await?.ok_or(NOT_FOUND)
}

async fn read(State(app): State<App>, me: Me, Path(id): Path<i64>) -> Res {
    let raw = load_raw(&app, &me, id).await?;
    let uid = me.id;
    let row = app
        .db
        .call(move |c| {
            let r = c.query_row(&format!("{ROW} WHERE m.id=?2"), [uid, id], row).optional()?;
            if r.is_some() {
                // Penanda baca lokal per user; status di Gmail tidak disentuh.
                c.execute("INSERT OR IGNORE INTO reads VALUES(?,?)", [uid, id])?;
            }
            Ok(r)
        })
        .await?
        .ok_or(NOT_FOUND)?;
    let (to, files) = tokio::task::spawn_blocking(move || match mail::parse(&raw) {
        Some(m) => (mail::recipients(&m), mail::attachments(&m)),
        None => Default::default(),
    })
    .await?;
    Ok(show(views::read(&me, Reading { row: &row, to: &to, files: &files })))
}

async fn body(State(app): State<App>, me: Me, Path(id): Path<i64>) -> Res {
    let raw = load_raw(&app, &me, id).await?;
    let html =
        tokio::task::spawn_blocking(move || mail::parse(&raw).map(|m| mail::body_html(&m)).unwrap_or_default()).await?;
    // Gambar dari luar sengaja dimuat; skrip, form, dan sumber lain tetap ditolak.
    let csp = "sandbox allow-popups allow-popups-to-escape-sandbox; default-src 'none'; style-src 'unsafe-inline'; \
         img-src data: https: http:; form-action 'none'; frame-ancestors 'self'";
    let doc = format!(
        "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><base target=\"_blank\">\
         <style>body{{margin:16px;background:#fff;color:#1a2220;font:15px/1.5 system-ui,sans-serif;overflow-wrap:break-word}}\
         img{{max-width:100%}}pre{{white-space:pre-wrap;font:inherit;margin:0}}</style>{html}"
    );
    Ok(([(header::CONTENT_SECURITY_POLICY, csp), (header::REFERRER_POLICY, "no-referrer")], Html(doc))
        .into_response())
}

async fn attachment(State(app): State<App>, me: Me, Path((id, n)): Path<(i64, usize)>) -> Res {
    let raw = load_raw(&app, &me, id).await?;
    let (name, bytes) = tokio::task::spawn_blocking(move || {
        let m = mail::parse(&raw)?;
        let name = mail::attachments(&m).into_iter().find(|a| a.index == n)?.name;
        Some((name, mail::attachment_bytes(&m, n)?))
    })
    .await?
    .ok_or(NOT_FOUND)?;
    let disposition = format!("attachment; filename*=UTF-8''{}", views::enc(&name));
    Ok(([(header::CONTENT_TYPE, "application/octet-stream".into()), (header::CONTENT_DISPOSITION, disposition)], bytes)
        .into_response())
}

/// Hanya memberi tahu "ada perubahan"; isinya diambil ulang lewat halaman yang hak aksesnya diperiksa.
async fn events(State(app): State<App>, me: Me) -> impl IntoResponse {
    let rx = app.sync.events.subscribe();
    let stream = futures_util::stream::unfold((app, rx, me.token), |(app, mut rx, token)| async move {
        loop {
            let got = tokio::time::timeout(Duration::from_secs(25), rx.recv()).await;
            // Sesi yang dicabut, atau hak akses yang berubah, langsung berlaku di sini.
            let me = load_me(&app, token.clone()).await.ok().flatten()?;
            let ev = match got {
                Err(_) => Event::default().comment("ping"),
                Ok(Err(RecvError::Closed)) => return None,
                Ok(Err(RecvError::Lagged(_))) => Event::default().event("mail").data("1"),
                Ok(Ok(acc)) => {
                    let sql = format!("SELECT 1 WHERE ?1=?1 AND {}", me.scope("?1"));
                    let visible = app.db.call(move |c| Ok(c.prepare(&sql)?.exists([acc])?)).await.unwrap_or(false);
                    if !visible {
                        continue;
                    }
                    Event::default().event("mail").data("1")
                }
            };
            return Some((Ok::<_, Infallible>(ev), (app, rx, token)));
        }
    });
    ([("x-accel-buffering", "no")], Sse::new(stream))
}

// ---------- generator alamat ----------

#[derive(serde::Deserialize)]
struct GeneratorQuery {
    acc: Option<String>,
    mode: Option<String>,
    tag: Option<String>,
    n: Option<String>,
}

async fn generator(State(app): State<App>, me: Me, Query(p): Query<GeneratorQuery>) -> Res {
    let (uid, scope) = (me.id, me.scope("a.id"));
    let accounts = app.db.call(move |c| list_accounts(c, uid, &scope)).await?;
    let n = p.n.and_then(|n| n.parse().ok()).unwrap_or(10_usize).clamp(1, alias::MAX);
    let tag = alias::clean_tag(p.tag.as_deref().unwrap_or(""));
    let plus = p.mode.as_deref() == Some("plus");
    let acc = p.acc.and_then(|a| a.parse::<i64>().ok());
    // Dicari di daftar yang sudah dibatasi hak akses, jadi id mailbox lain tidak menghasilkan apa pun.
    let email = accounts.iter().find(|a| Some(a.id) == acc).map(|a| a.email.clone());
    let made = email.as_deref().map(|e| if plus { alias::plus(e, &tag, n) } else { alias::dots(e, n) });
    Ok(show(views::generator(
        &me,
        views::Generator { accounts: &accounts, acc, plus, tag: &tag, n, email: email.as_deref(), made: made.as_deref() },
    )))
}

// ---------- akun Gmail (admin) ----------

pub struct AccountRow {
    pub id: i64,
    pub email: String,
    pub label: String,
    pub color: String,
    pub paused: bool,
    pub status: String,
    pub error: String,
    pub synced: Option<i64>,
    pub unread: i64,
}

fn list_accounts(c: &Connection, uid: i64, scope: &str) -> Result<Vec<AccountRow>, Error> {
    let sql = format!(
        "SELECT a.id,a.email,a.label,a.color,a.paused,a.status,a.error,a.synced,
         (SELECT count(*) FROM messages m WHERE m.account_id=a.id AND m.uid>0 AND m.seen=0
           AND NOT EXISTS(SELECT 1 FROM reads r WHERE r.user_id=?1 AND r.message_id=m.id))
         FROM accounts a WHERE {scope} ORDER BY a.label COLLATE NOCASE"
    );
    Ok(c.prepare(&sql)?
        .query_map([uid], |r| {
            Ok(AccountRow {
                id: r.get(0)?,
                email: r.get(1)?,
                label: r.get(2)?,
                color: r.get(3)?,
                paused: r.get(4)?,
                status: r.get(5)?,
                error: r.get(6)?,
                synced: r.get(7)?,
                unread: r.get(8)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

async fn accounts_page(app: &App, me: &Me, ok: Option<&str>, error: Option<&str>, email: &str) -> Res {
    let uid = me.id;
    let list = app.db.call(move |c| list_accounts(c, uid, "1")).await?;
    Ok(show(views::accounts(me, &list, ok, error, email, app.temporary_data)))
}
async fn accounts(State(app): State<App>, Admin(me): Admin, Query(n): Query<Note>) -> Res {
    accounts_page(&app, &me, n.text(), None, "").await
}

fn app_password(s: &str) -> Result<String, &'static str> {
    // Google menampilkan App Password dalam kelompok empat huruf berspasi.
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if s.len() == 16 && s.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Ok(s)
    } else {
        Err("App Password harus 16 huruf. Ini bukan password Gmail biasa.")
    }
}
fn label(s: &str, email: &str) -> String {
    let s: String = s.trim().chars().take(40).collect();
    if s.is_empty() { email.into() } else { s }
}

const COLORS: [&str; 10] = [
    "#2f7f79", "#c2571a", "#4a63c8", "#a83a6b", "#6b8e23", "#8a5cc2", "#b8860b", "#2b8bbd", "#b03a2e", "#5f6b6d",
];

async fn account_add(State(app): State<App>, Admin(me): Admin, form: Body) -> Res {
    let f = checked(&me, form)?;
    let email = f.get("email").trim().to_lowercase();
    let valid = email.len() <= 254
        && email.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.'))
        && email.bytes().all(|b| b.is_ascii_graphic() && !b"\"\\<>".contains(&b));
    if !valid {
        return accounts_page(&app, &me, None, Some("Alamat email tidak valid."), &email).await;
    }
    let secret = match app_password(f.get("secret")) {
        Ok(s) => s,
        Err(e) => return accounts_page(&app, &me, None, Some(e), &email).await,
    };
    let e2 = email.clone();
    if app.db.call(move |c| Ok(c.prepare("SELECT 1 FROM accounts WHERE email=?")?.exists([e2])?)).await? {
        return accounts_page(&app, &me, None, Some("Akun ini sudah ada."), &email).await;
    }
    if let Err(e) = sync::test_login(&app, &email, &secret).await {
        return accounts_page(&app, &me, None, Some(&e.text()), &email).await;
    }
    let (sealed, label) = (auth::seal(&app.cfg.key, &email, &secret)?, label(f.get("label"), &email));
    let id = app
        .db
        .call(move |c| {
            let n: i64 = c.query_row("SELECT count(*) FROM accounts", [], |r| r.get(0))?;
            let since = db::now() - 30 * 86400;
            c.execute(
                "INSERT INTO accounts(email,label,color,secret,since) VALUES(?,?,?,?,?)",
                (email, label, COLORS[n as usize % COLORS.len()], sealed, since),
            )?;
            Ok(c.last_insert_rowid())
        })
        .await?;
    sync::start(&app, id).await;
    Ok(Redirect::to("/accounts?ok=added").into_response())
}

async fn account_info(app: &App, id: i64) -> Res<(String, bool)> {
    app.db
        .call(move |c| {
            Ok(c.query_row("SELECT email,paused FROM accounts WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?)
        })
        .await?
        .ok_or(NOT_FOUND)
}

async fn account_edit(State(app): State<App>, Admin(me): Admin, Path(id): Path<i64>, form: Body) -> Res {
    let f = checked(&me, form)?;
    let (email, paused) = account_info(&app, id).await?;
    let color = f.get("color").to_string();
    if color.len() != 7 || !color.starts_with('#') || !color[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return accounts_page(&app, &me, None, Some("Warna tidak valid."), "").await;
    }
    let mut sealed = None;
    if !f.get("secret").trim().is_empty() {
        let secret = match app_password(f.get("secret")) {
            Ok(s) => s,
            Err(e) => return accounts_page(&app, &me, None, Some(e), "").await,
        };
        if let Err(e) = sync::test_login(&app, &email, &secret).await {
            return accounts_page(&app, &me, None, Some(&e.text()), "").await;
        }
        sealed = Some(auth::seal(&app.cfg.key, &email, &secret)?);
    }
    let (label, restart) = (label(f.get("label"), &email), sealed.is_some() && !paused);
    app.db
        .call(move |c| {
            c.execute(
                "UPDATE accounts SET label=?,color=?,secret=coalesce(?,secret) WHERE id=?",
                (label, color, sealed, id),
            )?;
            Ok(())
        })
        .await?;
    if restart {
        sync::start(&app, id).await;
    }
    Ok(Redirect::to("/accounts?ok=saved").into_response())
}

async fn account_pause(State(app): State<App>, Admin(me): Admin, Path(id): Path<i64>, form: Body) -> Res {
    let pause = checked(&me, form)?.get("paused") == "1";
    account_info(&app, id).await?;
    sync::stop(&app, id).await;
    app.db
        .call(move |c| {
            Ok(c.execute("UPDATE accounts SET paused=?,status='waiting',error='' WHERE id=?", (pause, id))?)
        })
        .await?;
    if !pause {
        sync::start(&app, id).await;
    }
    let _ = app.sync.events.send(id);
    Ok(Redirect::to("/accounts?ok=saved").into_response())
}

async fn account_delete(State(app): State<App>, Admin(me): Admin, Path(id): Path<i64>, form: Body) -> Res {
    checked(&me, form)?;
    sync::stop(&app, id).await;
    app.db
        .call(move |c| {
            c.execute("DELETE FROM accounts WHERE id=?", [id])?;
            // Kembalikan ruang disk dan buang sisa data dari berkas WAL.
            c.prepare("PRAGMA incremental_vacuum")?.query_map([], |_| Ok(()))?.for_each(drop);
            c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
            Ok(())
        })
        .await?;
    let _ = app.sync.events.send(id);
    Ok(Redirect::to("/accounts?ok=deleted").into_response())
}

// ---------- user (admin) ----------

pub struct UserRow {
    pub id: i64,
    pub username: String,
    pub admin: bool,
    pub all: bool,
    pub active: bool,
    pub grants: HashSet<i64>,
}

async fn users_page(app: &App, me: &Me, ok: Option<&str>, error: Option<&str>) -> Res {
    let uid = me.id;
    let (list, accounts) = app
        .db
        .call(move |c| {
            let mut list = c
                .prepare("SELECT id,username,admin,all_accounts,active FROM users ORDER BY username")?
                .query_map([], |r| {
                    Ok(UserRow {
                        id: r.get(0)?,
                        username: r.get(1)?,
                        admin: r.get(2)?,
                        all: r.get(3)?,
                        active: r.get(4)?,
                        grants: HashSet::new(),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for u in &mut list {
                u.grants = c
                    .prepare_cached("SELECT account_id FROM grants WHERE user_id=?")?
                    .query_map([u.id], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
            }
            Ok((list, list_accounts(c, uid, "1")?))
        })
        .await?;
    Ok(show(views::users(me, &list, &accounts, ok, error)))
}
async fn users(State(app): State<App>, Admin(me): Admin, Query(n): Query<Note>) -> Res {
    users_page(&app, &me, n.text(), None).await
}

fn set_grants(c: &Connection, uid: i64, ids: &[i64]) -> Result<(), Error> {
    c.execute("DELETE FROM grants WHERE user_id=?", [uid])?;
    for id in ids {
        c.execute("INSERT OR IGNORE INTO grants SELECT ?,id FROM accounts WHERE id=?", [uid, *id])?;
    }
    Ok(())
}

async fn user_add(State(app): State<App>, Admin(me): Admin, form: Body) -> Res {
    let f = checked(&me, form)?;
    let name = match auth::valid_username(f.get("username"))
        .and_then(|n| auth::valid_password(f.get("password")).map(|()| n))
    {
        Ok(n) => n,
        Err(e) => return users_page(&app, &me, None, Some(&e)).await,
    };
    let hash = auth::hash_password(f.get("password").into()).await?;
    let (admin, all, ids) = (f.get("role") == "admin", f.get("all") == "1", f.ids("acc"));
    let added = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "INSERT OR IGNORE INTO users(username,pass_hash,admin,all_accounts,created) VALUES(?,?,?,?,?)",
                (name, hash, admin, all, db::now()),
            )?;
            if n == 1 {
                set_grants(&tx, tx.last_insert_rowid(), &ids)?;
            }
            tx.commit()?;
            Ok(n == 1)
        })
        .await?;
    if !added {
        return users_page(&app, &me, None, Some("Username sudah dipakai.")).await;
    }
    Ok(Redirect::to("/users?ok=added").into_response())
}

/// Menjalankan perubahan user, lalu membatalkannya bila tidak tersisa admin aktif.
async fn change_user(
    app: &App,
    me: &Me,
    code: &str,
    f: impl FnOnce(&Connection) -> Result<bool, Error> + Send + 'static,
) -> Res {
    let result = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            if !f(&tx)? {
                return Ok(None);
            }
            let admins: i64 = tx.query_row("SELECT count(*) FROM users WHERE admin=1 AND active=1", [], |r| r.get(0))?;
            if admins > 0 {
                tx.commit()?;
            }
            Ok(Some(admins > 0))
        })
        .await?;
    match result {
        None => Err(NOT_FOUND),
        Some(false) => users_page(app, me, None, Some("Harus ada minimal satu admin aktif.")).await,
        Some(true) => Ok(Redirect::to(&format!("/users?ok={code}")).into_response()),
    }
}

async fn user_edit(State(app): State<App>, Admin(me): Admin, Path(id): Path<i64>, form: Body) -> Res {
    let f = checked(&me, form)?;
    let (admin, all, active, ids) =
        (f.get("role") == "admin", f.get("all") == "1", f.get("active") == "1", f.ids("acc"));
    change_user(&app, &me, "saved", move |c| {
        let old: Option<(bool, bool)> = c
            .query_row("SELECT admin,active FROM users WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some(old) = old else { return Ok(false) };
        c.execute("UPDATE users SET admin=?,all_accounts=?,active=? WHERE id=?", (admin, all, active, id))?;
        set_grants(c, id, &ids)?;
        if old != (admin, active) {
            c.execute("DELETE FROM sessions WHERE user_id=?", [id])?;
        }
        Ok(true)
    })
    .await
}

async fn user_password(State(app): State<App>, Admin(me): Admin, Path(id): Path<i64>, form: Body) -> Res {
    let f = checked(&me, form)?;
    if let Err(e) = auth::valid_password(f.get("password")) {
        return users_page(&app, &me, None, Some(&e)).await;
    }
    save_password(&app, id, f.get("password").into()).await?;
    Ok(Redirect::to("/users?ok=saved").into_response())
}

async fn user_delete(State(app): State<App>, Admin(me): Admin, Path(id): Path<i64>, form: Body) -> Res {
    checked(&me, form)?;
    change_user(&app, &me, "deleted", move |c| Ok(c.execute("DELETE FROM users WHERE id=?", [id])? == 1)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_input_is_quoted() {
        assert_eq!(fts_query("budi OR \"x* -- "), "\"budi\"* \"OR\"* \"\"\"x*\"*");
        assert_eq!(fts_query("\" * -"), "");
    }

    #[test]
    fn forwarded_ip_only_from_private_proxy_and_last_entry() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", "1.1.1.1, 9.9.9.9".parse().unwrap());
        assert_eq!(client_ip(&h, "10.0.0.2".parse().unwrap()), "9.9.9.9");
        assert_eq!(client_ip(&h, "8.8.8.8".parse().unwrap()), "8.8.8.8");
    }
}
