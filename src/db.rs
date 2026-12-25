use crate::Error;
use rusqlite::Connection;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS users(
  id INTEGER PRIMARY KEY AUTOINCREMENT, username TEXT NOT NULL UNIQUE, pass_hash TEXT NOT NULL,
  admin INTEGER NOT NULL DEFAULT 0, all_accounts INTEGER NOT NULL DEFAULT 0,
  active INTEGER NOT NULL DEFAULT 1, created INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sessions(
  token_hash TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  csrf TEXT NOT NULL, expires INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS sessions_user ON sessions(user_id);
CREATE TABLE IF NOT EXISTS accounts(
  id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL UNIQUE, label TEXT NOT NULL, color TEXT NOT NULL,
  secret BLOB NOT NULL, paused INTEGER NOT NULL DEFAULT 0, since INTEGER NOT NULL, uidvalidity INTEGER,
  status TEXT NOT NULL DEFAULT 'waiting', error TEXT NOT NULL DEFAULT '', synced INTEGER);
CREATE TABLE IF NOT EXISTS grants(
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  PRIMARY KEY(user_id, account_id)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS grants_account ON grants(account_id);
CREATE TABLE IF NOT EXISTS messages(
  id INTEGER PRIMARY KEY AUTOINCREMENT, account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  uid INTEGER NOT NULL, date INTEGER NOT NULL, from_name TEXT NOT NULL, from_addr TEXT NOT NULL,
  subject TEXT NOT NULL, preview TEXT NOT NULL, attachments INTEGER NOT NULL, seen INTEGER NOT NULL,
  -- uid negatif = folder Spam, yang di IMAP punya penomoran sendiri.
  UNIQUE(account_id, uid));
CREATE INDEX IF NOT EXISTS messages_date ON messages(date DESC, id DESC);
CREATE INDEX IF NOT EXISTS messages_account ON messages(account_id, date DESC, id DESC);
CREATE TABLE IF NOT EXISTS raws(
  message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, raw BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS reads(
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  PRIMARY KEY(user_id, message_id)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS reads_message ON reads(message_id);
CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(sender, subject, body, tokenize='unicode61 remove_diacritics 2');
INSERT INTO fts(fts, rank) VALUES('secure-delete', 1);
CREATE TRIGGER IF NOT EXISTS messages_fts AFTER DELETE ON messages BEGIN DELETE FROM fts WHERE rowid=old.id; END;
";

impl Db {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let c = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        c.execute_batch(
            "PRAGMA auto_vacuum=INCREMENTAL; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;",
        )?;
        c.execute_batch(SCHEMA)?;
        // Kolom yang ditambah setelah rilis pertama; database lama tetap terpakai.
        for (table, column, def) in [
            ("messages", "code", "TEXT NOT NULL DEFAULT ''"),
            ("accounts", "spam_validity", "INTEGER"),
        ] {
            let sql = "SELECT 1 FROM pragma_table_info(?) WHERE name=?";
            if !c.prepare(sql)?.exists([table, column])? {
                c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {def}"))?;
            }
        }
        Ok(Self(Arc::new(Mutex::new(c))))
    }

    /// Menjalankan pekerjaan database di luar thread async.
    pub async fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let db = self.0.clone();
        tokio::task::spawn_blocking(move || f(&mut db.lock().unwrap_or_else(|e| e.into_inner()))).await?
    }
}

/// Memeriksa apakah folder data ikut hilang saat container diganti. `mountinfo` = /proc/self/mountinfo.
pub fn data_is_temporary(mountinfo: &str, data: &Path, in_container: bool) -> bool {
    // Kolom ke-4 adalah asal mount, kolom ke-5 tujuannya. Yang terakhir menang bila bertumpuk.
    let source = mountinfo.lines().filter_map(|l| {
        let mut f = l.split(' ').skip(3);
        let (root, target) = (f.next()?, f.next()?);
        (Path::new(target) == data).then_some(root)
    });
    match source.last() {
        None => in_container,
        // Volume tanpa nama dari instruksi VOLUME: Docker menamainya dengan 64 digit hex.
        Some(root) => root
            .strip_suffix("/_data")
            .and_then(|r| r.rsplit('/').next())
            .is_some_and(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_temporary_data() {
        let d = Path::new("/data");
        let line = |n: &str| format!("1 2 8:1 / / rw - ext4 x rw\n3 1 8:1 /var/lib/docker/volumes/{n}/_data /data rw - ext4 x rw");
        assert!(data_is_temporary(&line(&"a1".repeat(32)), d, true));
        assert!(!data_is_temporary(&line("afmail-data"), d, true));
        assert!(!data_is_temporary("3 1 8:1 /srv/afmail /data rw - ext4 x rw", d, true));
        assert!(data_is_temporary("1 2 0:5 / / rw - overlay x rw", d, true));
        assert!(!data_is_temporary("1 2 8:1 / / rw - ext4 x rw", d, false));
    }

    #[test]
    fn upgrades_first_release_database() {
        let p = std::env::temp_dir().join(format!("afmail-mig-{}.db", crate::auth::token()));
        Db::open(&p).unwrap();
        Connection::open(&p)
            .unwrap()
            .execute_batch("ALTER TABLE messages DROP COLUMN code; ALTER TABLE accounts DROP COLUMN spam_validity;")
            .unwrap();
        for _ in 0..2 {
            let db = Db::open(&p).unwrap();
            db.0.lock().unwrap().execute_batch("SELECT code FROM messages; SELECT spam_validity FROM accounts;").unwrap();
        }
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
    }
}
