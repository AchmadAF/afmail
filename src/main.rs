mod alias;
mod auth;
mod db;
mod mail;
mod sync;
mod views;
mod web;

use std::{net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

pub struct Config {
    pub key: [u8; 32],
    pub data: PathBuf,
    pub bind: SocketAddr,
    /// Cookie `Secure`. Hanya dimatikan untuk pengembangan lewat http://127.0.0.1.
    pub secure: bool,
    /// Server IMAP palsu tanpa TLS untuk pengujian; hanya alamat loopback yang diterima.
    pub test_imap: Option<SocketAddr>,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl Config {
    fn load() -> Result<Self, Error> {
        let key = env("AFMAIL_KEY").ok_or("AFMAIL_KEY belum diisi. Buat dengan: openssl rand -hex 32")?;
        let key = hex::decode(key)
            .ok()
            .and_then(|k| <[u8; 32]>::try_from(k).ok())
            .ok_or("AFMAIL_KEY harus 64 karakter hex. Buat dengan: openssl rand -hex 32")?;
        let test_imap = match env("AFMAIL_TEST_IMAP") {
            Some(a) => {
                let a: SocketAddr = a.parse()?;
                if !a.ip().is_loopback() {
                    return Err("AFMAIL_TEST_IMAP hanya boleh alamat loopback".into());
                }
                Some(a)
            }
            None => None,
        };
        Ok(Self {
            key,
            data: env("AFMAIL_DATA").unwrap_or_else(|| "/data".into()).into(),
            bind: bind_addr()?,
            secure: env("AFMAIL_INSECURE_COOKIE").as_deref() != Some("1"),
            test_imap,
        })
    }
}

fn bind_addr() -> Result<SocketAddr, Error> {
    Ok(env("AFMAIL_BIND").unwrap_or_else(|| "0.0.0.0:8080".into()).parse()?)
}

pub struct State {
    pub cfg: Config,
    pub db: db::Db,
    pub sync: sync::Manager,
    pub limiter: auth::Limiter,
    /// Folder data tidak dipasangi volume permanen.
    pub temporary_data: bool,
}
pub type App = Arc<State>;

/// Dipakai HEALTHCHECK Docker, supaya image tidak perlu curl.
async fn health() -> Result<(), Error> {
    let port = bind_addr()?.port();
    let check = async {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
        s.write_all(b"GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n").await?;
        let mut out = String::new();
        s.read_to_string(&mut out).await?;
        if out.split_whitespace().nth(1) == Some("200") { Ok(()) } else { Err(Error::from("tidak sehat")) }
    };
    tokio::time::timeout(Duration::from_secs(4), check).await?
}

async fn run() -> Result<(), Error> {
    let cfg = Config::load()?;
    std::fs::create_dir_all(&cfg.data)?;
    let db = db::Db::open(&cfg.data.join("afmail.db"))
        .map_err(|e| format!("tidak bisa membuka database di {}: {e}", cfg.data.display()))?;

    if db.call(|c| Ok(c.query_row("SELECT count(*) FROM users", [], |r| r.get::<_, i64>(0))?)).await? == 0 {
        let (Some(name), Some(pass)) = (env("AFMAIL_ADMIN_USER"), env("AFMAIL_ADMIN_PASSWORD")) else {
            return Err("belum ada user: isi AFMAIL_ADMIN_USER dan AFMAIL_ADMIN_PASSWORD".into());
        };
        let name = auth::valid_username(&name)?;
        auth::valid_password(&pass)?;
        let hash = auth::hash_password(pass).await?;
        db.call(move |c| {
            c.execute("INSERT INTO users(username,pass_hash,admin,created) VALUES(?,?,1,?)", (name, hash, db::now()))?;
            Ok(())
        })
        .await?;
        println!("admin pertama dibuat");
    }

    let bind = cfg.bind;
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let temporary_data = db::data_is_temporary(&mounts, &cfg.data, std::path::Path::new("/.dockerenv").exists());
    if temporary_data {
        eprintln!("PERINGATAN: {} bukan volume permanen; semua data hilang saat deploy berikutnya", cfg.data.display());
    }
    let app: App =
        Arc::new(State { cfg, db, sync: Default::default(), limiter: Default::default(), temporary_data });
    sync::start_all(&app).await?;
    let listener = tokio::net::TcpListener::bind(bind).await?;
    println!("afmail berjalan di {bind}");
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    // Koneksi SSE tidak pernah selesai sendiri, jadi langsung keluar; SQLite aman terhadap ini.
    tokio::select! {
        r = axum::serve(listener, web::router(app).into_make_service_with_connect_info::<SocketAddr>()) => r?,
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    Ok(())
}

#[tokio::main]
async fn main() {
    let r = if std::env::args().nth(1).as_deref() == Some("health") { health().await } else { run().await };
    if let Err(e) = r {
        eprintln!("afmail: {e}");
        std::process::exit(1);
    }
    std::process::exit(0);
}
