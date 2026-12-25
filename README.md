# afmail

Web untuk membaca email masuk dari banyak akun Gmail di satu tempat. Rust, SQLite, satu container.
afmail hanya membaca: tidak ada yang dikirim, dihapus, atau ditandai "sudah dibaca" di Gmail.

## Alur rilis

Setiap push ke `main` menjalankan `.github/workflows/image.yml` di GitHub Actions: build, semua tes, uji nyala container,
lalu kirim image ke `ghcr.io/achmadaf/afmail`. Dokploy tidak pernah mem-build; ia menarik image itu saat kamu menekan **Deploy**.
Kalau ada tes yang gagal, tidak ada image yang dikirim. Pull request hanya di-build dan diuji.

## Deploy di Dokploy

1. **Create Service > Compose**, jenis **Docker Compose**.
2. Sumbernya **Raw**: tempel isi [`docker-compose.yml`](docker-compose.yml).
3. **Environment**:

   ```
   AFMAIL_KEY=<hasil: openssl rand -hex 32>
   AFMAIL_ADMIN_USER=admin
   AFMAIL_ADMIN_PASSWORD=<minimal 10 karakter>
   ```

   Simpan salinan `AFMAIL_KEY` di tempat aman. Kalau hilang atau berubah, semua App Password harus diisi ulang.
   Kalau password memuat tanda `$`, tulis `$$`.
4. **Domains**: pilih service `afmail`, container port `8080`, aktifkan HTTPS. Login hanya bekerja lewat HTTPS.
5. **Deploy**, buka domainnya, login. Setelah itu `AFMAIL_ADMIN_USER` dan `AFMAIL_ADMIN_PASSWORD` boleh dihapus;
   keduanya hanya dipakai saat belum ada user.

Pindah dari Application ke Compose: pakai `AFMAIL_KEY` yang sama, hentikan Application lama dan lepas domainnya, baru deploy
Compose. Data ikut terbawa bila Application memakai Volume Mount bernama `afmail-data`.

### Supaya data tetap ada setiap deploy

Semua data ada di volume `afmail-data`, yang dibuat otomatis oleh `docker-compose.yml` dan tidak ikut diganti saat deploy.
Yang bisa menghilangkannya hanya menghapus volume itu, misalnya bila opsi hapus volume dicentang saat menghapus service.
Akun Gmail tetap bisa login hanya bila `AFMAIL_KEY` tidak berubah.

Kalau volumenya bermasalah, admin melihat peringatan di halaman **Akun** dan log memuat baris `PERINGATAN`.

### Memasang versi baru

Setelah workflow **Image** selesai, tekan **Deploy** di aplikasi afmail di Dokploy. Dokploy menarik `latest` yang terbaru.

### Kembali ke versi lama

Ganti tag image di compose dari `latest` ke `sha-xxxxxxx` (tercantum di ringkasan tiap workflow), lalu Deploy.

## Menambah akun Gmail

1. Aktifkan Verifikasi 2 Langkah di akun Google.
2. Buat App Password di <https://myaccount.google.com/apppasswords>.
3. Di afmail buka **Akun**, isi alamat Gmail dan App Password. Login diuji dulu sebelum disimpan.

Tambah satu akun dulu. Google bisa menolak login pertama dari IP server; kalau begitu, periksa email peringatan
keamanan dari Google dan setujui aktivitasnya, lalu coba lagi.

## Perilaku

- Diambil: INBOX sejak 30 hari sebelum akun ditambahkan, lalu semua email baru. Salinan ini terus bertambah.
- Folder Spam ikut disalin dan diperiksa tiap sekitar 5 menit. Bila tidak muncul, nyalakan **Show in IMAP** untuk Spam di
  Gmail, Settings > Labels.
- Menu **Generator** membuat variasi alamat dari akun yang tertaut: dot trick (`bu.di@gmail.com`, khusus @gmail.com) dan
  plus trick (`budi+toko@gmail.com`). Semuanya masuk ke mailbox yang sama.
- Kode verifikasi (OTP) dari email 24 jam terakhir tampil di daftar dengan tombol salin.
- Email yang dihapus atau diarsipkan di Gmail juga hilang dari afmail.
- Membuka email di afmail hanya menandainya terbaca untuk user itu di afmail.
- Email lebih besar dari 60 MB hanya ditampilkan header-nya.
- **Admin** melihat semua mailbox serta mengelola akun dan user. **User biasa** hanya membaca mailbox yang diizinkan admin.
- App Password dienkripsi di database. Isi email tidak dienkripsi, jadi lindungi server dan backup volume `/data`.

## Pasang di HP

- Android (Chrome): menu ⋮ > **Tambahkan ke layar utama** > **Instal**.
- iPhone (Safari): tombol Bagikan > **Tambah ke Layar Utama**.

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
