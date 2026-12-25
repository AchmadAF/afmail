//! Sinkronisasi IMAP satu arah. Hanya LIST, EXAMINE, SEARCH, FETCH BODY.PEEK, dan IDLE yang dipakai,
//! sehingga tidak ada apa pun yang berubah di Gmail.
use crate::{App, Error, auth, db, mail};
use async_imap::{
    Client, Session,
    extensions::idle::IdleResponse,
    imap_proto::{MailboxDatum, NameAttribute, Response, Status},
};
use futures_util::TryStreamExt;
use std::{
    collections::{HashMap, HashSet},
    fmt,
    future::Future,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::{Mutex, Semaphore, broadcast},
    task::JoinHandle,
    time::timeout,
};
use tokio_rustls::{TlsConnector, rustls};

trait Io: AsyncRead + AsyncWrite + Unpin + Send + fmt::Debug {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + fmt::Debug> Io for T {}
type Imap = Session<Box<dyn Io>>;

pub enum Fail {
    /// Google menolak kredensial; mencoba terus-menerus hanya memicu pemblokiran.
    Auth(String),
    Other(String),
}
impl Fail {
    pub fn text(self) -> String {
        match self {
            Fail::Auth(s) | Fail::Other(s) => s,
        }
    }
}
impl<E: Into<Error>> From<E> for Fail {
    fn from(e: E) -> Self {
        Fail::Other(e.into().to_string())
    }
}

pub struct Manager {
    tasks: Mutex<HashMap<i64, JoinHandle<()>>>,
    /// Sinkronisasi awal bergiliran, dua akun sekaligus.
    initial: Semaphore,
    pub events: broadcast::Sender<i64>,
}
impl Default for Manager {
    fn default() -> Self {
        Self { tasks: Default::default(), initial: Semaphore::new(2), events: broadcast::channel(256).0 }
    }
}

pub async fn start_all(app: &App) -> Result<(), Error> {
    let ids = app
        .db
        .call(|c| {
            c.execute("UPDATE accounts SET status='waiting', error='' WHERE paused=0", [])?;
            let mut q = c.prepare("SELECT id FROM accounts WHERE paused=0 ORDER BY id")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?)
        })
        .await?;
    for id in ids {
        start(app, id).await;
    }
    Ok(())
}

async fn halt(tasks: &mut HashMap<i64, JoinHandle<()>>, id: i64) {
    if let Some(t) = tasks.remove(&id) {
        t.abort();
        let _ = t.await;
    }
}
pub async fn start(app: &App, id: i64) {
    let mut tasks = app.sync.tasks.lock().await;
    halt(&mut tasks, id).await;
    tasks.insert(id, tokio::spawn(worker(app.clone(), id)));
}
pub async fn stop(app: &App, id: i64) {
    halt(&mut *app.sync.tasks.lock().await, id).await;
}

async fn step<T, E: Into<Fail>>(secs: u64, f: impl Future<Output = Result<T, E>>) -> Result<T, Fail> {
    match timeout(Duration::from_secs(secs), f).await {
        Ok(r) => r.map_err(Into::into),
        Err(_) => Err(Fail::Other("Gmail tidak merespons (timeout).".into())),
    }
}

static TLS: LazyLock<TlsConnector> = LazyLock::new(|| {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    // ring cukup dengan kompiler C biasa; aws-lc memperberat build image.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versi TLS bawaan")
        .with_root_certificates(roots)
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
});

async fn connect(app: &App, email: &str, password: &str) -> Result<Imap, Fail> {
    let io: Box<dyn Io> = step(20, async {
        Ok::<_, Fail>(match app.cfg.test_imap {
            Some(a) => Box::new(TcpStream::connect(a).await?) as Box<dyn Io>,
            None => {
                let tcp = TcpStream::connect(("imap.gmail.com", 993)).await?;
                Box::new(TLS.connect("imap.gmail.com".try_into()?, tcp).await?)
            }
        })
    })
    .await?;
    let mut client = Client::new(io);
    if step(20, client.read_response()).await?.is_none() {
        return Err(Fail::Other("Gmail menutup koneksi.".into()));
    }
    step(30, async {
        client.login(email, password).await.map_err(|(e, _)| {
            use async_imap::error::Error as E;
            let s = e.to_string();
            let low = s.to_lowercase();
            let temporary = ["unavailable", "too many", "try again", "temporar"].iter().any(|t| low.contains(t));
            match e {
                E::No(_) | E::Bad(_) if !temporary => Fail::Auth(format!(
                    "Login ditolak Google. Periksa App Password dan Verifikasi 2 Langkah. ({})",
                    // Ambil kalimat dari server saja, tanpa pembungkus debug milik library.
                    s.split('"').nth(1).unwrap_or(&s).chars().take(200).collect::<String>()
                )),
                _ => Fail::Other(s),
            }
        })
    })
    .await
}

/// Tes login untuk form tambah akun / ganti App Password.
pub async fn test_login(app: &App, email: &str, password: &str) -> Result<(), Fail> {
    let mut s = connect(app, email, password).await?;
    step(20, s.examine("INBOX")).await?;
    let _ = timeout(Duration::from_secs(5), s.logout()).await;
    Ok(())
}

/// Pengganti `uid_search` bawaan, yang mengembalikan himpunan kosong saat koneksi putus atau
/// server menjawab NO. Di sini itu fatal: cache akan dianggap terhapus semua.
/// Nilai kedua: isi mailbox berubah selama perintah berjalan.
async fn search(s: &mut Imap, query: &str) -> Result<(HashSet<u32>, bool), Fail> {
    let id = s.run_command(format!("UID SEARCH {query}")).await?;
    let (mut uids, mut changed) = (HashSet::new(), false);
    loop {
        let Some(r) = s.read_response().await? else {
            return Err(Fail::Other("Koneksi terputus.".into()));
        };
        match r.parsed() {
            Response::MailboxData(MailboxDatum::Search(ids)) => uids.extend(ids.iter().copied()),
            Response::MailboxData(MailboxDatum::Exists(_)) | Response::Expunge(_) => changed = true,
            Response::Done { tag, status, .. } if *tag == id => {
                return match status {
                    Status::Ok => Ok((uids, changed)),
                    _ => Err(Fail::Other("Gmail menolak pencarian email.".into())),
                };
            }
            _ => {}
        }
    }
}

struct Incoming {
    uid: u32,
    date: i64,
    raw: Vec<u8>,
}

fn list(uids: impl Iterator<Item = u32>) -> String {
    uids.map(|u| u.to_string()).collect::<Vec<_>>().join(",")
}

const BATCH_BYTES: u64 = 8 << 20;
const MAX_MESSAGE: u64 = 60 << 20;

/// Folder yang disalin. Uid folder Spam disimpan sebagai bilangan negatif.
#[derive(Clone, Copy, PartialEq)]
enum Folder {
    Inbox,
    Spam,
}
impl Folder {
    fn sign(self) -> i64 {
        if self == Folder::Spam { -1 } else { 1 }
    }
    fn filter(self) -> &'static str {
        if self == Folder::Spam { "uid<0" } else { "uid>0" }
    }
}

/// Satu putaran sinkronisasi. `true` bila perlu diulang karena ada email baru.
async fn sync_once(app: &App, s: &mut Imap, id: i64, since: i64, folder: Folder) -> Result<bool, Fail> {
    let day = chrono::DateTime::from_timestamp(since, 0).unwrap_or_default().format("%d-%b-%Y");
    let (all, new1) = step(60, search(s, &format!("SINCE {day}"))).await?;
    let (unseen, new2) = step(60, search(s, &format!("SINCE {day} UNSEEN"))).await?;
    let unseen = Arc::new(unseen);

    let (all2, unseen2) = (all.clone(), unseen.clone());
    let (have, changed) = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let rows: Vec<(i64, u32, bool)> = tx
                .prepare(&format!("SELECT id,abs(uid),seen FROM messages WHERE account_id=? AND {}", folder.filter()))?
                .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?;
            let (mut have, mut changed) = (HashSet::new(), false);
            for (mid, uid, seen) in rows {
                if !all2.contains(&uid) {
                    tx.execute("DELETE FROM messages WHERE id=?", [mid])?;
                    changed = true;
                    continue;
                }
                have.insert(uid);
                let now_seen = !unseen2.contains(&uid);
                if now_seen != seen {
                    tx.execute("UPDATE messages SET seen=? WHERE id=?", (now_seen, mid))?;
                    changed = true;
                }
            }
            tx.commit()?;
            Ok((have, changed))
        })
        .await?;
    if changed {
        let _ = app.sync.events.send(id);
    }

    let mut missing: Vec<u32> = all.difference(&have).copied().collect();
    missing.sort_unstable_by(|a, b| b.cmp(a)); // terbaru dulu
    for chunk in missing.chunks(200) {
        let mut meta: Vec<(u32, u64, i64)> = step(120, async {
            let st = s.uid_fetch(list(chunk.iter().copied()), "(UID RFC822.SIZE INTERNALDATE)").await?;
            st.try_filter_map(|f| async move {
                Ok(f.uid.map(|u| {
                    let date = f.internal_date().map_or_else(db::now, |d| d.timestamp());
                    (u, f.size.unwrap_or(0) as u64, date)
                }))
            })
            .try_collect()
            .await
        })
        .await?;
        meta.retain(|m| chunk.contains(&m.0));
        meta.sort_unstable_by(|a, b| b.0.cmp(&a.0));

        let mut rest = &meta[..];
        while let Some(first) = rest.first() {
            let mut n = 1;
            let huge = first.1 > MAX_MESSAGE;
            let mut bytes = first.1;
            while !huge && n < rest.len().min(25) && bytes + rest[n].1 <= BATCH_BYTES {
                bytes += rest[n].1;
                n += 1;
            }
            let (batch, tail) = rest.split_at(n);
            rest = tail;
            let dates: HashMap<u32, i64> = batch.iter().map(|m| (m.0, m.2)).collect();
            let what = if huge { "(UID BODY.PEEK[HEADER])" } else { "(UID BODY.PEEK[])" };
            let mails: Vec<Incoming> = step(300, async {
                let st = s.uid_fetch(list(batch.iter().map(|m| m.0)), what).await?;
                st.try_filter_map(|f| {
                    let hit = f.uid.and_then(|uid| {
                        let raw = if huge {
                            [f.header()?, b"\r\n(Email ini terlalu besar untuk diunduh. Buka di Gmail.)"].concat()
                        } else {
                            f.body()?.to_vec()
                        };
                        Some(Incoming { uid, date: *dates.get(&uid)?, raw })
                    });
                    async move { Ok(hit) }
                })
                .try_collect()
                .await
            })
            .await?;
            let unseen = unseen.clone();
            app.db.call(move |c| store(c, id, folder, mails, &unseen)).await?;
            let _ = app.sync.events.send(id);
        }
    }
    Ok(new1 || new2 || !missing.is_empty())
}

fn store(
    c: &mut rusqlite::Connection,
    id: i64,
    folder: Folder,
    mails: Vec<Incoming>,
    unseen: &HashSet<u32>,
) -> Result<(), Error> {
    let tx = c.transaction()?;
    for m in mails {
        let s = mail::summary(&m.raw);
        let n = tx.execute(
            "INSERT OR IGNORE INTO messages(account_id,uid,date,from_name,from_addr,subject,preview,attachments,seen,code)
             VALUES(?,?,?,?,?,?,?,?,?,?)",
            (
                id, m.uid as i64 * folder.sign(), m.date, &s.from_name, &s.from_addr, &s.subject, &s.preview, s.attachments,
                !unseen.contains(&m.uid), &s.code,
            ),
        )?;
        if n == 1 {
            let mid = tx.last_insert_rowid();
            tx.execute("INSERT INTO raws VALUES(?,?)", (mid, &m.raw))?;
            tx.execute(
                "INSERT INTO fts(rowid,sender,subject,body) VALUES(?,?,?,?)",
                (mid, format!("{} {}", s.from_name, s.from_addr), &s.subject, &s.text),
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

async fn set_status(app: &App, id: i64, status: &'static str, error: String) {
    let r = app
        .db
        .call(move |c| {
            c.execute(
                "UPDATE accounts SET status=?1, error=?2, synced=CASE WHEN ?1='ok' THEN ?3 ELSE synced END WHERE id=?4",
                (status, error, db::now(), id),
            )?;
            Ok(())
        })
        .await;
    if let Err(e) = r {
        eprintln!("akun {id}: gagal menyimpan status: {e}");
    }
    let _ = app.sync.events.send(id);
}

/// Membuka folder hanya-baca. Bila penomoran uid-nya berubah, salinan folder itu diisi ulang.
async fn open(app: &App, s: &mut Imap, id: i64, folder: Folder, name: &str) -> Result<(), Fail> {
    let validity = step(30, s.examine(name)).await?.uid_validity;
    let column = if folder == Folder::Spam { "spam_validity" } else { "uidvalidity" };
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            let old: Option<u32> =
                tx.query_row(&format!("SELECT {column} FROM accounts WHERE id=?"), [id], |r| r.get(0))?;
            if old != validity {
                tx.execute(&format!("DELETE FROM messages WHERE account_id=? AND {}", folder.filter()), [id])?;
                tx.execute(&format!("UPDATE accounts SET {column}=? WHERE id=?"), (validity, id))?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(())
}

async fn sync_folder(app: &App, s: &mut Imap, id: i64, since: i64, folder: Folder) -> Result<(), Fail> {
    // Dibatasi agar respons server yang aneh tidak menjadi putaran tanpa henti.
    for _ in 0..5 {
        if !sync_once(app, s, id, since, folder).await? {
            break;
        }
    }
    Ok(())
}

/// Nama folder Spam berbeda menurut bahasa akun, jadi dicari lewat atribut \\Junk.
async fn find_spam(s: &mut Imap) -> Result<Option<String>, Fail> {
    step(30, async {
        let names = s.list(None, Some("\"*\"")).await?;
        names
            .try_filter_map(|n| async move {
                Ok(n.attributes().contains(&NameAttribute::Junk).then(|| n.name().to_string()))
            })
            .try_collect::<Vec<_>>()
            .await
    })
    .await
    .map(|v| v.into_iter().next())
}

const SPAM_EVERY: Duration = Duration::from_secs(5 * 60);

async fn session(app: &App, id: i64, healthy: &mut bool, spam_due: &mut Instant) -> Result<(), Fail> {
    let (email, secret, since) = app
        .db
        .call(move |c| {
            Ok(c.query_row("SELECT email,secret,since FROM accounts WHERE id=?", [id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, i64>(2)?))
            })?)
        })
        .await?;
    let password = auth::open(&app.cfg.key, &email, &secret).ok_or_else(|| {
        Fail::Auth("App Password tidak bisa dibuka (AFMAIL_KEY berubah). Masukkan ulang App Password.".into())
    })?;

    let permit = app.sync.initial.acquire().await?;
    set_status(app, id, "syncing", String::new()).await;
    let mut s = connect(app, &email, &password).await?;
    open(app, &mut s, id, Folder::Inbox, "INBOX").await?;
    let mut permit = Some(permit);
    loop {
        sync_folder(app, &mut s, id, since, Folder::Inbox).await?;
        permit.take();
        *healthy = true;
        set_status(app, id, "ok", String::new()).await;

        if Instant::now() >= *spam_due {
            // Bila gagal, koneksi diulang; jeda panjang ini mencegah Spam mengganggu inbox terus-menerus.
            *spam_due = Instant::now() + Duration::from_secs(3600);
            if let Some(name) = find_spam(&mut s).await? {
                open(app, &mut s, id, Folder::Spam, &name).await?;
                sync_folder(app, &mut s, id, since, Folder::Spam).await?;
                // Kembali ke inbox, termasuk mengambil yang datang selama Spam dibuka.
                open(app, &mut s, id, Folder::Inbox, "INBOX").await?;
                sync_folder(app, &mut s, id, since, Folder::Inbox).await?;
            }
            *spam_due = Instant::now() + SPAM_EVERY;
        }

        let mut idle = s.idle();
        step(30, idle.init()).await?;
        let (wait, _stop) = idle.wait_with_timeout(Duration::from_secs(600));
        // Batas luar perlu karena keepalive server mengulang batas dalam.
        match timeout(Duration::from_secs(5 * 60), wait).await {
            Ok(Ok(IdleResponse::ManualInterrupt)) => return Err(Fail::Other("Koneksi terputus.".into())),
            Ok(Err(e)) => return Err(e.into()),
            _ => {}
        }
        drop(_stop);
        s = step(30, idle.done()).await?;
    }
}

async fn worker(app: App, id: i64) {
    let mut wait = 5;
    let mut spam_due = Instant::now();
    loop {
        let mut healthy = false;
        let r = session(&app, id, &mut healthy, &mut spam_due).await;
        if healthy {
            wait = 5;
        }
        let pause = match r {
            Ok(()) => wait,
            Err(Fail::Auth(e)) => {
                eprintln!("akun {id}: login ditolak");
                set_status(&app, id, "auth", e).await;
                30 * 60
            }
            Err(Fail::Other(e)) => {
                eprintln!("akun {id}: {e}");
                set_status(&app, id, "error", e).await;
                wait
            }
        };
        tokio::time::sleep(Duration::from_secs(pause)).await;
        wait = (wait * 2).min(300);
    }
}
