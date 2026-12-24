// Filter SVG sebagai backdrop hanya digambar Chromium; browser lain akan kehilangan blur bila dipaksa.
if (navigator.userAgentData?.brands.some((b) => b.brand === "Chromium")) document.documentElement.classList.add("refract");

for (const b of document.querySelectorAll("[data-open]")) {
  b.addEventListener("click", () => document.getElementById(b.dataset.open).showModal());
}

const fmt = (root) => {
  const now = new Date();
  for (const t of root.querySelectorAll("time")) {
    const d = new Date(t.dateTime);
    const o = d.toDateString() === now.toDateString()
      ? { hour: "2-digit", minute: "2-digit" }
      : { day: "numeric", month: "short", ...(d.getFullYear() !== now.getFullYear() && { year: "numeric" }), hour: "2-digit", minute: "2-digit" };
    t.textContent = d.toLocaleString("id-ID", o);
    t.title = d.toLocaleString("id-ID", { dateStyle: "full", timeStyle: "short" });
  }
};
fmt(document);

if (document.querySelector("[data-live]")) {
  let timer, busy = false, again = false;
  const refresh = async () => {
    if (busy) { again = true; return; }
    busy = true;
    try {
      // Hasil POST tidak punya halaman GET dengan query yang sama, jadi pakai path saja.
      const r = await fetch(location.pathname + location.search);
      if (r.redirected) { location.reload(); return; }
      if (!r.ok) return;
      const doc = new DOMParser().parseFromString(await r.text(), "text/html");
      fmt(doc);
      for (const el of document.querySelectorAll("[data-live]")) {
        const n = doc.querySelector(`[data-live="${el.dataset.live}"]`);
        if (n && n.innerHTML !== el.innerHTML) el.innerHTML = n.innerHTML;
      }
    } catch { /* EventSource akan menyambung lagi */ } finally {
      busy = false;
      if (again) { again = false; schedule(); }
    }
  };
  const schedule = () => { clearTimeout(timer); timer = setTimeout(refresh, 400); };
  const es = new EventSource("/events");
  let opened = false;
  es.addEventListener("mail", schedule);
  es.onopen = () => { if (opened) schedule(); opened = true; };
}
