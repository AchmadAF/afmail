#!/usr/bin/env python3
"""Uji menyeluruh afmail terhadap server IMAP palsu. Pakai: tests/e2e.py <path-binary>

Hanya memakai pustaka standar. Set KEEP=1 agar server tetap hidup setelah uji (untuk dilihat di browser).
"""
import datetime, email.message, http.client, os, re, signal, socket, socketserver, subprocess, sys, tempfile, threading, time, urllib.parse

UTC = datetime.timezone.utc
NOW = datetime.datetime.now(UTC)
COMMANDS, BOXES = [], {}
SEARCH_NO = threading.Event()

class Box:
    def __init__(self, pw):
        self.pw, self.validity, self.msgs, self.next = pw, 1, {}, 1
        self.spam = None
        self.lock, self.conns, self.version = threading.RLock(), set(), 0
    def add(self, raw, seen=False, days=0):
        with self.lock:
            uid, self.next = self.next, self.next + 1
            self.msgs[uid] = [raw, seen, NOW - datetime.timedelta(days=days, seconds=-uid)]
            self.version += 1
            return uid

class Imap(socketserver.StreamRequestHandler):
    def say(self, s):
        self.wfile.write(s if isinstance(s, bytes) else s.encode() + b"\r\n")
    def handle(self):
        try: self.serve()
        except (OSError, ValueError): pass
    def serve(self):
        self.say("* OK Fake ready")
        box, known = None, 0
        while line := self.rfile.readline():
            tag, _, cmd = line.decode().strip().partition(" ")
            COMMANDS.append(cmd.split(" ")[0] if not cmd.startswith("UID") else cmd)
            up = cmd.upper()
            if up.startswith("LOGIN"):
                user, pw = re.findall(r'"([^"]*)"', cmd)
                b = BOXES.get(user)
                if b and b.pw == pw:
                    box = home = b; box.conns.add(self.connection); self.say(f"{tag} OK logged in")
                else: self.say(f"{tag} NO [AUTHENTICATIONFAILED] Invalid credentials (Failure)")
            elif up.startswith("EXAMINE"):
                box = home.spam if "Sampah" in cmd else home
                with box.lock:
                    self.say("* FLAGS (\\Seen)"); self.say(f"* {len(box.msgs)} EXISTS"); self.say("* 0 RECENT")
                    self.say(f"* OK [UIDVALIDITY {box.validity}] ok"); self.say(f"{tag} OK [READ-ONLY] done")
            elif up.startswith("UID SEARCH"):
                if SEARCH_NO.is_set(): self.say(f"{tag} NO busy"); continue
                since = datetime.datetime.strptime(re.search(r"SINCE (\S+)", cmd)[1], "%d-%b-%Y").replace(tzinfo=UTC)
                with box.lock:
                    if "UNSEEN" not in up: known = box.version
                    u = [str(k) for k, m in box.msgs.items() if m[2] >= since and not ("UNSEEN" in up and m[1])]
                self.say("* SEARCH " + " ".join(u) if u else "* SEARCH"); self.say(f"{tag} OK done")
            elif up.startswith("UID FETCH"):
                uids = [int(x) for x in cmd.split(" ")[2].split(",")]
                with box.lock: items = [(i, box.msgs[i]) for i in uids if i in box.msgs]
                for uid, (raw, seen, date) in items:
                    if "BODY.PEEK[]" in up:
                        self.say(b"* %d FETCH (UID %d BODY[] {%d}\r\n" % (uid, uid, len(raw)) + raw + b")\r\n")
                    else:
                        d = date.strftime("%d-%b-%Y %H:%M:%S +0000")
                        self.say(f'* {uid} FETCH (UID {uid} RFC822.SIZE {len(raw)} INTERNALDATE "{d}")')
                self.say(f"{tag} OK done")
            elif up.startswith("LIST"):
                self.say('* LIST (\\HasNoChildren) "/" "INBOX"'); self.say('* LIST (\\HasNoChildren \\Junk) "/" "[Gmail]/Sampah Spam"')
                self.say(f"{tag} OK done")
            elif up == "IDLE":
                self.say("+ idling")
                # Seperti server asli: perubahan sejak perintah terakhir dikirim saat IDLE dimulai.
                seen, stop = known, threading.Event()
                def watch():
                    v = seen
                    while not stop.wait(0.05):
                        if box.version != v:
                            v = box.version
                            try: self.say(f"* {len(box.msgs)} EXISTS")
                            except OSError: return
                t = threading.Thread(target=watch, daemon=True); t.start()
                done = self.rfile.readline(); stop.set(); t.join()
                if not done: return
                self.say(f"{tag} OK idle done")
            elif up == "LOGOUT": self.say("* BYE"); self.say(f"{tag} OK"); return
            else: self.say(f"{tag} BAD unknown")

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = daemon_threads = True

def mail(subject, sender, text="", html=None, files=(), inline=None):
    m = email.message.EmailMessage()
    m["Subject"], m["From"], m["To"] = subject, sender, "saya@gmail.com"
    m.set_content(text or "kosong")
    if html:
        m.add_alternative(html, subtype="html")
        if inline: m.get_payload()[1].add_related(inline, "image", "png", cid="<logo@x>")
    for name, data in files: m.add_attachment(data, maintype="application", subtype="octet-stream", filename=name)
    return m.as_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")

PORT = None
class Web:
    def __init__(self): self.cookie = ""
    def req(self, method, path, form=None, headers=None):
        c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=20)
        h = {"Cookie": self.cookie, "Origin": f"http://127.0.0.1:{PORT}", **(headers or {})}
        body = None
        if form is not None: body = urllib.parse.urlencode(form); h["Content-Type"] = "application/x-www-form-urlencoded"
        c.request(method, path, body, h); r = c.getresponse(); data = r.read()
        if sc := r.getheader("set-cookie"): self.cookie = sc.split(";")[0]
        r.text, r.data = data.decode("utf-8", "replace"), data
        return r
    def get(self, p): return self.req("GET", p)
    def post(self, p, form=(), csrf=None):
        if csrf is None: csrf = re.search(r'name="csrf" value="(\w+)"', self.get("/password").text)[1]
        return self.req("POST", p, [("csrf", csrf), *(form.items() if isinstance(form, dict) else form)])
    def login(self, u, p): return self.req("POST", "/login", {"username": u, "password": p})

passed = 0
def ok(cond, name):
    global passed
    if not cond: raise AssertionError(name)
    passed += 1; print("ok  ", name, flush=True)
def until(f, name, secs=12):
    end = time.time() + secs
    while time.time() < end:
        if f(): return ok(True, name)
        time.sleep(0.1)
    ok(False, name)
def free():
    with socket.socket() as s: s.bind(("127.0.0.1", 0)); return s.getsockname()[1]

def main(binary):
    global PORT
    A, B = "budi@gmail.com", "toko@gmail.com"
    PA, PB = "abcdabcdabcdabcd", "efghefghefghefgh"
    a, b = BOXES.setdefault(A, Box(PA)), BOXES.setdefault(B, Box(PB))
    png = b"\x89PNG\r\n\x1a\n" + b"0" * 40
    a.add(mail("Sangat lama", "x@y.z"), days=60)
    for i in range(60): a.add(mail(f"Laporan {i}", "Kantor <kantor@corp.id>", f"isi laporan nomor {i}"), seen=True, days=3)
    a.add(mail("Promo spesial", "Toko <promo@shop.id>", "teks", files=[("tagihan é.pdf", b"PDFDATA\x00\xff")], inline=png,
        html='<p>Halo</p><script>alert(1)</script><img src="cid:logo@x"><img src="https://track.er/p.gif"><a href="https://shop.id">beli</a>'))
    b.add(mail("Kode OTP 445566", "Bank <otp@bank.id>", "RAHASIA kode kamu 445566"))
    a.spam, b.spam = Box(""), Box("")
    a.spam.add(mail("Menang undian", "Penipu <x@spam.xyz>", "klik di sini"))
    imap = Server(("127.0.0.1", 0), Imap); threading.Thread(target=imap.serve_forever, daemon=True).start()
    PORT = free()
    data = tempfile.mkdtemp(prefix="afmail-e2e-")
    env = {"PATH": os.environ["PATH"], "AFMAIL_KEY": "11" * 32, "AFMAIL_DATA": data, "AFMAIL_BIND": f"127.0.0.1:{PORT}",
        "AFMAIL_INSECURE_COOKIE": "1", "AFMAIL_TEST_IMAP": "127.0.0.1:%d" % imap.server_address[1]}
    ok(subprocess.run([binary], env=env, capture_output=True).returncode == 1, "tanpa admin pertama: menolak jalan")
    log = open(data + "/log", "wb")
    def boot(**extra):
        p = subprocess.Popen([binary], env={**env, **extra}, stdout=log, stderr=log)
        for _ in range(100):
            try: Web().get("/health"); return p
            except OSError: time.sleep(0.05)
        raise RuntimeError("server tidak menyala: " + open(data + "/log").read())
    proc = boot(AFMAIL_ADMIN_USER="Admin", AFMAIL_ADMIN_PASSWORD="password-admin")
    try:
        ok(subprocess.run([binary, "health"], env=env).returncode == 0, "perintah health")
        adm, usr, anon = Web(), Web(), Web()
        for p in ["/", "/m/1", "/m/1/body", "/m/1/a/0", "/events", "/accounts", "/users", "/password"]:
            r = anon.get(p); ok(r.status == 303 and r.getheader("location") == "/login", f"tanpa login ditolak: {p}")
        ok(adm.login("admin", "salah-sekali").status == 401, "password salah ditolak")
        ok(adm.login("admin", "password-admin").status == 303, "admin login")
        ok(adm.req("POST", "/users", {}, {"Origin": "https://jahat.id"}).status == 403, "POST lintas situs ditolak")
        ok(adm.post("/users", {}, csrf="x").status == 403, "CSRF token salah ditolak")

        r = adm.post("/accounts", {"email": A, "secret": "zzzzzzzzzzzzzzzz"}); ok("Login ditolak Google" in r.text, "App Password salah: pesan jelas")
        ok("16 huruf" in adm.post("/accounts", {"email": A, "secret": "pendek"}).text, "format App Password dicek")
        ok(adm.post("/accounts", {"email": A, "secret": "abcd abcd abcd abcd", "label": "Budi"}).status == 303, "akun A ditambah (App Password berspasi)")
        ok(adm.post("/accounts", {"email": B, "secret": PB, "label": "Toko"}).status == 303, "akun B ditambah")
        ok("sudah ada" in adm.post("/accounts", {"email": A, "secret": PA}).text, "akun ganda ditolak")
        until(lambda: "Promo spesial" in (t := adm.get("/").text) and "Kode OTP" in t, "inbox gabungan terisi")
        until(lambda: adm.get("/accounts").text.count("Tersambung") == 2, "kedua akun tersambung")
        t = adm.get("/").text
        nxt = re.search(r'href="(/\?before=[^"]+)"', t)[1]; p2 = adm.get(nxt).text
        ids = re.findall(r'href="/m/(\d+)"', t + p2)
        ok(len(ids) == len(set(ids)) == 62, "halaman berikutnya lengkap tanpa duplikat, email >30 hari tidak ikut")
        ok("Sangat lama" not in t + p2, "email lama tidak diambil")

        ok("Promo" in adm.get("/?q=prom+shop").text and "Laporan 5<" not in adm.get("/?q=prom").text, "pencarian awalan kata")
        ok(adm.get("/?q=%22+OR+*+NEAR(").status == 200, "pencarian dengan sintaks aneh aman")
        ok("Kode OTP" not in adm.get("/?acc=1").text, "filter akun")
        promo = re.search(r'href="/m/(\d+)"', adm.get("/?q=promo").text)[1]
        otp = re.search(r'href="/m/(\d+)"', adm.get("/?q=otp").text)[1]
        ok('class="unread"' in adm.get("/?q=promo").text, "belum dibaca ditandai")
        t = adm.get(f"/m/{promo}").text
        ok("tagihan é.pdf" in t and "diblokir" not in t and t.count("/a/") == 1, "halaman baca: lampiran, tanpa pemberitahuan gambar")
        r = adm.get(f"/m/{promo}/body"); csp = r.getheader("content-security-policy")
        ok("<script" not in r.text and "data:image/png;base64" in r.text and "sandbox" in csp and "default-src 'none'" in csp, "isi email bersih dan gambar cid tampil")
        ok("https://track.er/p.gif" in r.text and "img-src data: https: http:;" in csp, "gambar luar langsung tampil")
        link = re.search(r'href="(/m/\d+/a/\d+)"', t)[1]; r = adm.get(link)
        ok(r.data == b"PDFDATA\x00\xff" and "attachment" in r.getheader("content-disposition"), "unduh lampiran")
        ok('class="unread"' not in adm.get("/?q=promo").text, "sudah dibaca secara lokal")

        # kode verifikasi, spam, pasang di HP
        ok('data-copy="445566"' in adm.get("/?q=otp").text and "data-copy" not in adm.get("/?q=promo").text, "kode OTP tampil di daftar")
        until(lambda: "Menang undian" in adm.get("/?spam=1").text, "folder Spam dibaca (nama folder dilokalkan)")
        t = adm.get("/?spam=1").text; ok("Promo" not in t and "Menang" not in adm.get("/").text and "/m/" not in adm.get("/?q=undian").text, "spam terpisah dari inbox")
        ok("/m/" in adm.get("/?spam=1&q=undian").text and "/m/" not in adm.get("/?spam=1&acc=2").text, "cari dan filter akun di Spam")
        spam = re.search(r'href="/m/(\d+)"', t)[1]; ok('href="/?spam=1"' in adm.get(f"/m/{spam}").text, "email spam bisa dibuka")
        r = anon.get("/manifest.webmanifest"); icons = re.findall(r'"src":"([^"]+)"', r.text)
        ok(r.status == 200 and len(icons) == 2 and all(anon.get(i).data[:4] == b"\x89PNG" for i in icons), "manifest dan ikon untuk dipasang di HP")

        # generator
        t = adm.get("/generator?acc=1&mode=dot&n=100").text; got = re.findall(r'aria-label="Salin ([^"]+)"', t)
        ok(len(got) == len(set(got)) == 7 and all(g.replace(".", "") == "budi@gmailcom" for g in got), "dot trick")
        t = adm.get("/generator?acc=2&mode=plus&n=3&tag=Promo").text; ok(all(f"toko+promo{i}@gmail.com" in t for i in (1, 2, 3)), "plus trick")
        ok(adm.get("/generator?acc=x&mode=%3Cb%3E&n=-1&tag=%3Cscript%3E").status == 200 and anon.get("/generator").status == 303, "generator: masukan aneh dan tanpa login")

        # hak akses
        ok(adm.post("/users", {"username": "sari", "password": "password-sari", "role": "user"}).status == 303, "user dibuat")
        ok(usr.login("sari", "password-sari").status == 303, "user login")
        ok("belum diberi akses" in usr.get("/").text and "/m/" not in usr.get("/").text, "user baru tidak melihat apa pun")
        sari = re.search(r'action="/users/(\d+)/password"', adm.get("/users").text.split('id="user-sari"')[1])[1]
        grant = lambda acc: adm.post(f"/users/{sari}", [("role", "user"), ("active", "1"), *(("acc", x) for x in acc)])
        ok(grant([1]).status == 303, "akses akun A diberikan")
        t = usr.get("/").text; ok("Promo" in t and "OTP" not in t and "toko@gmail.com" not in t, "user hanya melihat akun A")
        ok("/m/" not in usr.get("/?acc=2").text and "/m/" not in usr.get("/?q=445566").text, "filter dan pencarian tidak membocorkan akun B")
        b.spam.add(mail("Spam milik B", "x@spam.xyz")); ok("Menang" in usr.get("/?spam=1").text and "/m/" not in usr.get("/?spam=1&acc=2").text, "Spam mengikuti hak akses mailbox")
        ok("budi+x@" in usr.get("/generator?acc=1&mode=plus&n=1&tag=x").text and "toko" not in usr.get("/generator?acc=2&mode=plus&n=1&tag=x").text.replace('placeholder="toko"', "").replace("budi+toko@", ""), "generator mengikuti hak akses mailbox")
        for p in [f"/m/{otp}", f"/m/{otp}/body", f"/m/{otp}/a/0"]: ok(usr.get(p).status == 404, f"user ditolak: {p}")
        ok(usr.get(f"/m/{promo}").status == 200, "user membuka email akun A")
        for p in ["/accounts", "/users"]: ok(usr.get(p).status == 403, f"user ditolak: GET {p}")
        for p in ["/accounts", "/accounts/1", "/accounts/1/pause", "/accounts/1/delete", "/users", f"/users/{sari}", "/users/1/password", "/users/1/delete"]:
            ok(usr.post(p, {"role": "admin", "active": "1"}).status == 403, f"user ditolak: POST {p}")

        # update langsung
        got = []
        def listen(w):
            c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=30); c.request("GET", "/events", headers={"Cookie": w.cookie}); r = c.getresponse()
            while line := r.readline():
                if line.startswith(b"event"): got.append(time.time())
            got.append("tutup")
        threading.Thread(target=listen, args=(usr,), daemon=True).start(); time.sleep(0.5); got.clear()
        b.add(mail("Rahasia B", "b@b.b")); until(lambda: "Rahasia B" in adm.get("/").text, "email baru masuk lewat IDLE")
        time.sleep(0.5); ok(not got, "user tidak diberi tahu soal akun B")
        a.add(mail("Baru di A", "a@a.a")); until(lambda: got, "user diberi tahu soal akun A"); ok("Baru di A" in usr.get("/").text, "email baru tampil untuk user")

        # perubahan dari Gmail
        with a.lock:
            uid = next(k for k, m in a.msgs.items() if b"Laporan 7\r" in m[0]); del a.msgs[uid]; a.version += 1
        until(lambda: "/m/" not in adm.get("/?q=%22laporan+7%22").text, "email yang dihapus di Gmail ikut hilang")
        count = lambda: len(re.findall(r'href="/m/', adm.get("/?acc=2").text))
        n = count(); SEARCH_NO.set(); b.version += 1
        until(lambda: "Gangguan" in adm.get("/accounts").text, "gangguan server terlihat di status")
        ok(count() == n > 0, "gangguan server tidak menghapus cache")
        ok("Promo" in adm.get("/?q=promo").text, "akun lain tetap jalan"); SEARCH_NO.clear()
        until(lambda: adm.get("/accounts").text.count("Tersambung") == 2, "pulih sendiri setelah gangguan", 20)
        for c in list(b.conns):
            try: c.shutdown(socket.SHUT_RDWR)
            except OSError: pass
        b.add(mail("Setelah putus", "b@b.b")); until(lambda: "Setelah putus" in adm.get("/").text, "sambung ulang setelah koneksi putus", 20)

        # jeda, ubah, hapus
        ok(adm.post("/accounts/2/pause", {"paused": "1"}).status == 303 and "Dijeda" in adm.get("/accounts").text, "akun dijeda")
        b.add(mail("Saat jeda", "b@b.b")); time.sleep(1); ok("Saat jeda" not in adm.get("/").text, "tidak sinkron saat dijeda")
        adm.post("/accounts/2/pause", {"paused": "0"}); until(lambda: "Saat jeda" in adm.get("/").text, "lanjut setelah jeda")
        ok(adm.post("/accounts/2", {"label": "Toko Baru", "color": "#123456", "secret": ""}).status == 303 and "Toko Baru" in adm.get("/").text, "label dan warna diubah")
        for i in range(400): b.add(mail(f"Banjir {i}", "b@b.b", "x" * 20000))
        time.sleep(0.4); ok(adm.post("/accounts/2/delete").status == 303, "akun dihapus saat sinkronisasi berjalan")
        time.sleep(1); t = adm.get("/").text; ok("Banjir" not in t and "OTP" not in t and adm.get(f"/m/{otp}").status == 404, "cache akun terhapus")
        raw = b"".join(open(f"{data}/{f}", "rb").read() for f in os.listdir(data) if f.startswith("afmail.db"))
        ok(b"445566" not in raw, "isi email tidak tersisa di berkas database"); ok(PA.encode() not in raw, "App Password tidak tersimpan polos")

        # sesi dan admin terakhir
        ok("minimal satu admin" in adm.post("/users/1", {"role": "user", "active": "1"}).text, "admin terakhir tidak bisa diturunkan")
        ok("minimal satu admin" in adm.post("/users/1", {"role": "admin"}).text, "admin terakhir tidak bisa dinonaktifkan")
        ok("minimal satu admin" in adm.post("/users/1/delete").text and adm.get("/users").status == 200, "admin terakhir tidak bisa dihapus")
        adm.post(f"/users/{sari}/password", {"password": "password-baru"}); ok(usr.get("/").status == 303, "reset password memutus sesi")
        ok(usr.login("sari", "password-baru").status == 303, "login dengan password baru")
        r = usr.post("/password", {"old": "password-baru", "new": "password-sendiri"}); ok(r.status == 303 and usr.get("/").status == 200, "user ganti password sendiri")
        adm.post(f"/users/{sari}", {"role": "user"}); ok(usr.get("/").status == 303 and usr.login("sari", "password-sendiri").status == 401, "nonaktif: sesi putus dan tidak bisa login")
        for _ in range(6): r = Web().login("penyerang", "x")
        ok(r.status == 429, "percobaan login dibatasi")
        old = Web(); old.cookie = adm.cookie; adm.post("/logout"); ok(old.get("/").status == 303, "logout mencabut sesi di server")

        # restart
        proc.send_signal(signal.SIGTERM); ok(proc.wait(5) == 0, "berhenti rapi saat SIGTERM")
        a.add(mail("Setelah restart", "a@a.a")); proc = boot(); adm.login("admin", "password-admin")
        until(lambda: "Setelah restart" in adm.get("/").text, "restart: data tetap ada dan sinkron otomatis")
        with a.lock: a.validity = 2
        for c in list(a.conns):
            try: c.shutdown(socket.SHUT_RDWR)
            except OSError: pass
        until(lambda: a.validity and "Tersambung" in adm.get("/accounts").text and "Promo" in adm.get("/?q=promo").text, "UIDVALIDITY berubah: cache diisi ulang", 20)
        proc.terminate(); proc.wait(); proc = boot(AFMAIL_KEY="22" * 32); adm.login("admin", "password-admin")
        until(lambda: "Masukkan ulang App Password" in adm.get("/accounts").text, "AFMAIL_KEY berubah: diminta isi ulang")
        ok(adm.post("/accounts/1", {"label": "Budi", "color": "#2f7f79", "secret": PA}).status == 303, "App Password diganti")
        until(lambda: "Tersambung" in adm.get("/accounts").text, "tersambung lagi")

        verbs = {re.sub(r"[\d,]+", "N", re.sub(r"SINCE \S+", "SINCE D", c)) for c in COMMANDS}; print("perintah IMAP:", sorted(verbs))
        ok(verbs <= {"LOGIN", "LIST", "EXAMINE", "IDLE", "DONE", "LOGOUT", "UID SEARCH SINCE D", "UID SEARCH SINCE D UNSEEN", "UID FETCH N (UID RFCN.SIZE INTERNALDATE)", "UID FETCH N (UID BODY.PEEK[])"}, "hanya perintah baca; status belum dibaca di Gmail tidak tersentuh")
        print(f"\n{passed} pemeriksaan lulus")
        if os.environ.get("KEEP"): print(f"http://127.0.0.1:{PORT} admin / password-admin", flush=True); time.sleep(int(os.environ["KEEP"]))
    except BaseException:
        log.flush(); print(open(data + "/log").read()[-3000:], file=sys.stderr); raise
    finally: proc.kill()

if __name__ == "__main__": main(sys.argv[1])
