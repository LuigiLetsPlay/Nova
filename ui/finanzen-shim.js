// Finanz-Cockpit IN NOVA: Das Cockpit wurde für claude.ai geschrieben und benutzt dort `claude.use("db")` usw.
// Hier stellt Nova dieselben Funktionen bereit – nur liegen die Daten auf seinem PC (cockpit.json im Nova-Ordner),
// und Nova liest und schreibt sie direkt. Nichts geht an claude.ai.
(function () {
  const T = window.__TAURI__;
  const invoke = (c, a) => T.core.invoke(c, a);
  document.documentElement.classList.add("in-nova");
  document.addEventListener("DOMContentLoaded", () => document.body.classList.add("in-nova"));
  // Frei auf dem Bildschirm (das Fenster ist durchsichtig und ohne Rahmen): Glas-Look, Schließen-Knopf, Esc
  (function frei() {
    const css = document.createElement("link"); css.rel = "stylesheet"; css.href = "finanzen-glas.css";
    document.head.append(css);
    document.documentElement.classList.add("frei");
    const zu = () => { try { T.window.getCurrentWindow().close(); } catch { window.close(); } };
    const knopf = () => {
      const b = document.createElement("button");
      b.type = "button"; b.className = "frei-zu"; b.title = "Schließen (Esc)"; b.setAttribute("aria-label", "Schließen"); b.textContent = "✕";
      b.onclick = zu; document.body.append(b);
    };
    if (document.body) knopf(); else document.addEventListener("DOMContentLoaded", knopf);
    document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !document.querySelector("dialog[open], .modal.open")) zu(); });
  })();

  let stand = null;            // ganzer Speicher {sammlung: {id: daten}}
  const hoerer = new Set();    // alle onSnapshot-Abos
  async function neuLaden() {
    try { stand = await invoke("cockpit_lesen"); } catch (e) { console.warn("Cockpit lesen:", e); stand = stand || {}; }
    for (const h of hoerer) { try { h(); } catch (e) { console.warn(e); } }
  }
  const bereit = neuLaden();
  // Hat Nova etwas eingetragen (oder ein anderes Fenster), sofort neu zeigen
  T.event.listen("cockpit-geaendert", () => neuLaden());

  const teile = (p) => String(p).split("/").filter(Boolean);
  const kopie = (v) => (v == null ? v : JSON.parse(JSON.stringify(v)));
  function docSnap(pfad) {
    const [s, id] = teile(pfad);
    const d = stand && stand[s] ? stand[s][id] : undefined;
    return { id, exists: d !== undefined && d !== null, data: () => kopie(d) };
  }
  function sammlungSnap(s, feld, richtung, max) {
    const m = (stand && stand[s]) || {};
    let docs = Object.keys(m).map((id) => ({ id, data: () => kopie(m[id]) }));
    if (feld) {
      docs.sort((a, b) => {
        const x = m[a.id] ? m[a.id][feld] : undefined, y = m[b.id] ? m[b.id][feld] : undefined;
        const r = x === y ? 0 : x === undefined ? 1 : y === undefined ? -1 : x < y ? -1 : 1;
        return richtung === "desc" ? -r : r;
      });
    }
    if (max) docs = docs.slice(0, max);
    return { docs, size: docs.length, empty: !docs.length };
  }
  async function schreiben(op, pfad, daten) {
    const id = await invoke("cockpit_schreiben", { op, pfad, daten: daten === undefined ? null : daten });
    await neuLaden();
    return id;
  }
  function abo(fn) {
    hoerer.add(fn);
    bereit.then(() => { if (hoerer.has(fn)) fn(); });
    return () => hoerer.delete(fn);
  }
  function doc(pfad) {
    return {
      id: teile(pfad)[1],
      get: async () => { await bereit; return docSnap(pfad); },
      set: (d) => schreiben("set", pfad, d),
      update: (d) => schreiben("update", pfad, d),
      delete: () => schreiben("delete", pfad, null),
      onSnapshot: (cb, err) => abo(() => { try { cb(docSnap(pfad)); } catch (e) { err && err(e); } }),
    };
  }
  function abfrage(s, feld, richtung, max) {
    return {
      orderBy: (f, r = "asc") => abfrage(s, f, r, max),
      limit: (n) => abfrage(s, feld, richtung, n),
      where: () => abfrage(s, feld, richtung, max),
      get: async () => { await bereit; return sammlungSnap(s, feld, richtung, max); },
      onSnapshot: (cb, err) => abo(() => { try { cb(sammlungSnap(s, feld, richtung, max)); } catch (e) { err && err(e); } }),
    };
  }
  const db = {
    doc,
    collection: (s) => ({ ...abfrage(s), doc: (id) => doc(`${s}/${id}`), add: async (d) => ({ id: await schreiben("add", s, d) }) }),
  };

  // Bilder (Lohnzettel, Kontoauszug) → als JPEG an die freie Google-Bild-KI, wie Nova selbst sieht
  async function alsJpeg(datei) {
    const url = URL.createObjectURL(datei);
    try {
      const img = await new Promise((ok, f) => { const i = new Image(); i.onload = () => ok(i); i.onerror = f; i.src = url; });
      const k = Math.min(1, 1600 / Math.max(img.width, img.height));
      const c = document.createElement("canvas"); c.width = Math.round(img.width * k); c.height = Math.round(img.height * k);
      c.getContext("2d").drawImage(img, 0, 0, c.width, c.height);
      return c.toDataURL("image/jpeg", 0.85).split(",")[1];
    } finally { URL.revokeObjectURL(url); }
  }
  async function frage(eingabe, opt = {}) {
    let text = typeof eingabe === "string" ? eingabe : (eingabe || []).map((m) => `${m.role === "assistant" ? "Antwort" : "Frage"}: ${m.content}`).join("\n");
    const roh = opt.images ? (Array.isArray(opt.images) || opt.images instanceof FileList ? Array.from(opt.images) : [opt.images]) : [];
    const bilder = [];
    for (const b of roh) { try { bilder.push(await alsJpeg(b)); } catch {} }
    try {
      const a = await invoke("cockpit_ki", { text, bilder });
      if (opt.onText) { try { opt.onText({ text: a, delta: a }); } catch {} }
      return { text: a, truncated: false };
    } catch (e) { throw { code: "unavailable", message: String(e), text: String(e) }; }
  }
  const sample = Object.assign((e, o) => frage(e, o), {
    json: async (e, o) => {
      const { text } = await frage(`${e}\nAntworte ausschließlich mit gültigem JSON, ohne Erklärung, ohne Markdown.`, o);
      const t = text.replace(/^```(json)?/i, "").replace(/```\s*$/, "").trim();
      const s = t.search(/[[{]/);
      return JSON.parse(s > 0 ? t.slice(s) : t);
    },
    limits: async () => ({ images: true }),
  });

  const assets = {
    upload: async (blob) => {
      const b64 = await new Promise((ok) => { const r = new FileReader(); r.onload = () => ok(String(r.result).split(",")[1]); r.readAsDataURL(blob); });
      const id = await invoke("cockpit_bild", { b64, typ: blob.type || "" });
      return { id, url: "", sizeBytes: blob.size, contentType: blob.type };
    },
    list: async () => ({ assets: [], usage: {} }),
    delete: async () => {},
  };
  // „Datei für Nova speichern“ braucht es nicht mehr – Nova hat die Daten ja selbst
  const downloads = { save: async () => true };

  window.claude = { use: async (name) => ({ db, sample, assets, downloads })[name] || null };

  // Der alte Weg „an Nova schicken“ (Datei / localhost) wird zum direkten Ablegen der Auswertung für Nova
  window.addEventListener("load", () => {
    window.pushToNova = async (daten) => { try { await invoke("cockpit_auswertung", { daten }); return true; } catch { return false; } };
    try { pushToNova = window.pushToNova; } catch {}
    document.addEventListener("click", (e) => { if (e.target.closest("[data-neuladen]")) location.reload(); });
  });
})();
