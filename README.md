# afmail

Web untuk membaca email masuk dari banyak akun Gmail di satu tempat. Rust, SQLite, satu container.
afmail hanya membaca: tidak ada yang dikirim, dihapus, atau ditandai "sudah dibaca" di Gmail.

## Alur rilis

Setiap push ke `main` menjalankan `.github/workflows/image.yml` di GitHub Actions: build, semua tes, uji nyala container,
kirim image ke `ghcr.io/achmadaf/afmail`, lalu minta Dokploy menariknya. Dokploy tidak pernah mem-build.
Kalau ada tes yang gagal, tidak ada image yang dikirim. Pull request hanya di-build dan diuji.

## Deploy di Dokploy

1. Push ke `main` dan tunggu workflow **Image** selesai, supaya image pertama ada di GHCR.
2. Di Dokploy buat **Application**, pilih provider **Docker** (bukan GitHub), lalu isi:
   - Docker Image: `ghcr.io/achmadaf/afmail:latest`
   - Registry URL: `ghcr.io`
   - Username: `AchmadAF`
   - Password: GitHub Personal Access Token (classic) yang hanya punya izin `read:packages`
3. **Environment**:

   ```
   AFMAIL_KEY=<hasil: openssl rand -hex 32>
   AFMAIL_ADMIN_USER=admin
   AFMAIL_ADMIN_PASSWORD=<minimal 10 karakter>
   ```

   Simpan salinan `AFMAIL_KEY` di tempat aman. Kalau hilang atau berubah, semua App Password harus diisi ulang.
4. **Advanced > Volumes**: tambah **Volume Mount**, nama `afmail-data`, mount path `/data`.
   Tanpa ini semua data hilang setiap redeploy. Kalau memakai bind mount, foldernya harus milik UID 10001.
5. **Advanced > Swarm Settings > Update Config**: set **Order** ke `stop-first`. Biarkan replica tetap 1.
6. **Domains**: tambah domain, container port `8080`, aktifkan HTTPS. Login hanya bekerja lewat HTTPS.
7. Deploy, buka domainnya, login. Setelah itu `AFMAIL_ADMIN_USER` dan `AFMAIL_ADMIN_PASSWORD` boleh dihapus;
   keduanya hanya dipakai saat belum ada user.

### Deploy otomatis

Isi tiga secret di GitHub, **Settings > Secrets and variables > Actions**:

- `DOKPLOY_URL`: alamat panel Dokploy, misalnya `https://dokploy.domainmu.com`
- `DOKPLOY_API_KEY`: dibuat di profil Dokploy, bagian API/CLI
- `DOKPLOY_APP_ID`: ID aplikasi, terlihat di URL halaman aplikasi di Dokploy (setelah `/application/`)

Tanpa secret ini image tetap dikirim, dan kamu tinggal menekan **Deploy** di Dokploy.

Kalau panel Dokploy ada di balik Cloudflare atau tidak dibuka ke internet, sambungkan lewat Tailscale:

1. Pasang Tailscale di server Dokploy, lalu catat IP-nya: `tailscale ip -4`.
2. Di admin Tailscale, **Access controls**, tambahkan `"tagOwners": {"tag:ci": ["autogroup:admin"]}`.
3. Buat OAuth client dengan scope **Auth Keys: Write** dan tag `tag:ci`.
4. Tambah secret GitHub `TS_OAUTH_CLIENT_ID` dan `TS_OAUTH_SECRET`.
5. Ubah `DOKPLOY_URL` menjadi `http://<IP Tailscale server>:3000`.

Batasi `tag:ci` di Access controls supaya hanya bisa ke port 3000 server Dokploy.

### Kembali ke versi lama

Ganti tag image di Dokploy dari `latest` ke `sha-xxxxxxx` (tercantum di ringkasan tiap workflow), lalu Deploy.

## Menambah akun Gmail

1. Aktifkan Verifikasi 2 Langkah di akun Google.
2. Buat App Password di <https://myaccount.google.com/apppasswords>.
3. Di afmail buka **Akun**, isi alamat Gmail dan App Password. Login diuji dulu sebelum disimpan.

Tambah satu akun dulu. Google bisa menolak login pertama dari IP server; kalau begitu, periksa email peringatan
keamanan dari Google dan setujui aktivitasnya, lalu coba lagi.

## Perilaku

- Diambil: INBOX sejak 30 hari sebelum akun ditambahkan, lalu semua email baru. Salinan ini terus bertambah.
- Email yang dihapus atau diarsipkan di Gmail juga hilang dari afmail.
- Membuka email di afmail hanya menandainya terbaca untuk user itu di afmail.
- Email lebih besar dari 60 MB hanya ditampilkan header-nya.
- **Admin** melihat semua mailbox serta mengelola akun dan user. **User biasa** hanya membaca mailbox yang diizinkan admin.
- App Password dienkripsi di database. Isi email tidak dienkripsi, jadi lindungi server dan backup volume `/data`.

## Backup

Volume `/data` berisi `afmail.db` beserta berkas `-wal` dan `-shm`. Hentikan aplikasi sebelum menyalinnya.

## Pengembangan

```
export AFMAIL_KEY=$(openssl rand -hex 32) AFMAIL_DATA=$HOME/.local/share/afmail AFMAIL_BIND=127.0.0.1:8080
export AFMAIL_INSECURE_COOKIE=1   # hanya untuk http://127.0.0.1
export AFMAIL_ADMIN_USER=admin AFMAIL_ADMIN_PASSWORD=ganti-password-ini
cargo run

cargo test
cargo build && python3 tests/e2e.py target/debug/afmail
```

Tampilan memakai Tailwind CSS dan daisyUI. Sumbernya `ui/app.css` dan kelas di `src/views.rs`; hasilnya `static/app.css`
ikut disimpan di repo. Setelah mengubah tampilan:

```
cd ui && npm ci && npm run build
```

Di WSL, set `CARGO_TARGET_DIR=$HOME/.cache/afmail-target` supaya build tidak lambat di `/mnt`.
Sesuaikan path binary pada perintah uji.
