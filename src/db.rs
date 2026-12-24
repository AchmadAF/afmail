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
