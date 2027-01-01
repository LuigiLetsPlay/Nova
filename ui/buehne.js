"use strict";
// ---------------------------------------------------------------------------
// Die Bühne: Nova tritt beiseite und baut LIVE Diagramme aus echten Daten (nichts Vorgefertigtes):
//  - Laufwerke: SSD/HDD, wie voll, was drauf liegt (Spiele, Programme, Ordner)
//  - Wetter-Karte: Landkarte mit dem Wetter in vielen Städten (ein einziger open-meteo-Abruf)
//  - Diagramm: beliebige Zahlen, die die KI gerade hat (Torte, Balken, Linie)
// Dazu die kurzen Aktions-Animationen (Discord stumm, Clip, Musik …): Gesicht blendet aus, ein Knopf
// erscheint, wird „gedrückt“, verschwindet – und Nova ist wieder da.
// ---------------------------------------------------------------------------
const stageEl = $("#stage"), stageBody = $("#stage-body"), stageLabel = $("#stage-label");
let stageGen = 0, stageKind = "", stageAt = 0;
const arr = (x) => (Array.isArray(x) ? x : x ? [x] : []);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const fmt = (n, d = 0) => Number(n || 0).toLocaleString("de-DE", { minimumFractionDigits: d, maximumFractionDigits: d });
const gb = (n) => (n >= 1000 ? `${fmt(n / 1000, 2)} TB` : `${fmt(n, n < 10 ? 1 : 0)} GB`);

function openStage(kind, label) {
  try { c3Weg(); } catch {}
  try { closeBrain(); closeCockpit(); } catch {}
  stageKind = kind; stageAt = Date.now();
  app.classList.add("stage-open");
  stageEl.classList.add("open");
  stageEl.setAttribute("aria-hidden", "false");
  stageLabel.textContent = label;
  stageBody.innerHTML = "";
  stageBody.className = `stage-body ${kind}`;
  try { setState("idle"); } catch {}
  return ++stageGen;
}
function closeStage() {
  try { c3Weg(); } catch {}
  if (!stageEl.classList.contains("open")) return;
  stageGen++;
  stageKind = "";
  stageEl.classList.remove("open");
  stageEl.setAttribute("aria-hidden", "true");
  app.classList.remove("stage-open");
}
const stageIsOpen = () => stageEl.classList.contains("open");
// Gleiche Ansicht gerade erst geöffnet (z. B. lokal UND nochmal von der KI)? Dann nicht neu aufbauen.
const stageFresh = (kind) => stageIsOpen() && stageKind === kind && Date.now() - stageAt < 25000;
$("#stage-close").onclick = closeStage;
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && stageIsOpen()) closeStage(); });

// Zahl hochzählen lassen (wirkt lebendig, ist aber der echte Wert)
function countUp(node, to, d = 0, suffix = "", ms = 900) {
  const t0 = performance.now();
  const step = (t) => {
    const k = Math.min(1, (t - t0) / ms), e = 1 - Math.pow(1 - k, 3);
    node.textContent = fmt(to * e, d) + suffix;
    if (k < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}
// Nach dem Einfügen einen Frame warten, dann animieren (CSS-Transitions greifen erst dann)
const nextFrame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
const fillColor = (p) => (p >= 0.9 ? "var(--danger)" : p >= 0.75 ? "var(--warn)" : "var(--accent)");
const PALETTE = ["#7fe8ff", "#ffc56b", "#9d8cff", "#6bffb0", "#ff8fb8", "#ff9f6b", "#6bb8ff", "#d6ff6b", "#c8a0ff", "#6bffe8"];

function donutSvg(parts, size = 150, stroke = 16) {
  // parts: [{wert, farbe}] – zusammen ≤ 1 (Rest bleibt als dunkler Ring sichtbar)
  const r = (size - stroke) / 2, c = 2 * Math.PI * r;
  let off = 0;
  const segs = parts.map((p) => {
    const len = Math.max(0, p.wert) * c;
    const s = `<circle class="seg" cx="${size / 2}" cy="${size / 2}" r="${r}" stroke="${p.farbe}" stroke-width="${stroke}"
      stroke-dasharray="0 ${c}" data-len="${len}" data-c="${c}" style="stroke-dashoffset:${-off}" />`;
    off += len;
    return s;
  }).join("");
  return `<svg class="donut" viewBox="0 0 ${size} ${size}" style="width:${size}px;height:${size}px">
    <circle cx="${size / 2}" cy="${size / 2}" r="${r}" stroke="rgba(255,255,255,0.07)" stroke-width="${stroke}" fill="none" />
    <g transform="rotate(-90 ${size / 2} ${size / 2})" fill="none">${segs}</g></svg>`;
}
function growSegments(root) {
  root.querySelectorAll("circle.seg").forEach((s, i) => {
    setTimeout(() => { s.style.strokeDasharray = `${s.dataset.len} ${s.dataset.c}`; }, i * 90);
  });
  root.querySelectorAll("[data-w]").forEach((b, i) => setTimeout(() => { b.style.width = b.dataset.w; }, 60 + i * 50));
}

// ---------------------------------------------------------------- Laufwerke
let laufwerkeLetzte = null;
async function showLaufwerke(neu) {
  if (!neu && stageFresh("laufwerke")) return laufwerkeLetzte;
  const gen = openStage("laufwerke", "SPEICHER // LAUFWERKE");
  stageBody.innerHTML = `<div class="st-drives" id="st-drives"><div class="st-wait"><span class="st-spin"></span>Ich lese deine Laufwerke …</div></div>
    <div class="st-split"><div class="st-panel" id="st-inhalt"><h5>Was liegt wo</h5><div class="st-wait"><span class="st-spin"></span>Ich zähle Spiele, Programme und Ordner …</div></div>
    <div class="st-panel" id="st-games"><h5>Größte Spiele</h5><div class="st-wait"><span class="st-spin"></span>…</div></div></div>`;
  let drives;
  try { drives = arr(await invoke("laufwerke")); } catch (e) {
    if (gen === stageGen) $("#st-drives").innerHTML = `<div class="st-err">Laufwerke nicht lesbar: ${esc(e)}</div>`;
    return null;
  }
  if (gen !== stageGen) return drives;
  laufwerkeLetzte = drives;
  drives.sort((a, b) => (b.system ? 1 : 0) - (a.system ? 1 : 0) || String(a.buchstabe).localeCompare(b.buchstabe));
  const box = $("#st-drives");
  box.innerHTML = "";
  drives.forEach((d, i) => {
    const used = Math.max(0, d.groesse_gb - d.frei_gb), p = d.groesse_gb ? used / d.groesse_gb : 0;
    const card = document.createElement("div");
    card.className = "st-drive klickbar";
    card.title = "Durchstöbern";
    card.onclick = () => showOrdner(`${d.buchstabe}:\\`);
    card.style.animationDelay = `${i * 90}ms`;
    card.innerHTML = `<div class="st-donut">${donutSvg([{ wert: p, farbe: fillColor(p) }])}
        <div class="st-center"><b class="pct">0 %</b><span>belegt</span></div></div>
      <div class="st-dname"><b>${esc(d.buchstabe)}:</b> <span class="badge ${d.typ === "SSD" ? "ssd" : d.typ === "HDD" ? "hdd" : ""}">${esc(d.typ === "?" ? "Laufwerk" : d.typ)}</span>${d.system ? '<span class="badge sys">Windows</span>' : ""}</div>
      <div class="st-dsub">${esc(d.name || d.modell || "")}</div>
      <div class="st-dfree"><b>${gb(d.frei_gb)}</b> frei von ${gb(d.groesse_gb)}</div>`;
    box.append(card);
    setTimeout(() => countUp(card.querySelector(".pct"), p * 100, 0, " %"), i * 90);
  });
  await nextFrame();
  growSegments(box);
  // Teil 2: Inhalt (dauert ein paar Sekunden – die Laufwerke stehen schon)
  invoke("laufwerk_inhalt").then((inh) => { if (gen === stageGen) renderInhalt(drives, inh || {}); })
    .catch((e) => { if (gen === stageGen) { $("#st-inhalt").innerHTML = `<h5>Was liegt wo</h5><div class="st-err">${esc(e)}</div>`; $("#st-games").innerHTML = ""; } });
  return drives;
}

// ---------------------------------------------------------------- Ordner durchstöbern (SSD/HDD, alles)
function fmtB(b) {
  b = Number(b) || 0;
  if (b >= 1073741824) return `${(b / 1073741824).toLocaleString("de-DE", { maximumFractionDigits: 1 })} GB`;
  if (b >= 1048576) return `${Math.round(b / 1048576)} MB`;
  return `${Math.max(1, Math.round(b / 1024))} KB`;
}
function fmtAlter(t) {
  if (t == null) return "";
  if (t === 0) return "heute"; if (t === 1) return "gestern";
  if (t < 60) return `vor ${t} Tagen`; if (t < 730) return `vor ${Math.round(t / 30)} Mon.`;
  return `vor ${Math.round(t / 365)} J.`;
}
let ordnerPfad = "";
async function showOrdner(pfad) {
  pfad = String(pfad || "C:\\").trim();
  if (/^[a-z]:?$/i.test(pfad)) pfad = pfad[0].toUpperCase() + ":\\";
  ordnerPfad = pfad;
  const gen = openStage("ordner", `SPEICHER // ${pfad.toUpperCase()}`);
  const teile = pfad.replace(/\\+$/, "").split("\\").filter(Boolean);
  const krumen = teile.map((t, i) => {
    const ziel = teile.slice(0, i + 1).join("\\") + (i === 0 ? "\\" : "");
    return `<button type="button" class="od-krume" data-p="${esc(ziel)}">${esc(t)}</button>`;
  }).join('<span class="od-sep">›</span>');
  stageBody.innerHTML = `<div class="od-kopf"><button type="button" class="od-zurueck" title="Alle Laufwerke">⌂</button>${krumen}<span class="od-summe" id="od-summe"></span></div>
    <div class="st-split od-split"><div class="st-panel od-liste" id="od-liste"><div class="st-wait"><span class="st-spin"></span>Ich zähle alles in ${esc(pfad)} … <small>(ein ganzes Laufwerk kann 1–2 Minuten dauern)</small></div></div>
    <div class="st-panel od-gross" id="od-gross"><h5>Größte Dateien</h5><div class="st-wait"><span class="st-spin"></span>…</div></div></div>`;
  stageBody.querySelector(".od-zurueck").onclick = () => showLaufwerke(true);
  stageBody.querySelectorAll(".od-krume").forEach((b) => { b.onclick = () => showOrdner(b.dataset.p); });
  let s;
  try { s = await invoke("ordner_groessen", { pfad }); } catch (e) {
    if (gen === stageGen) $("#od-liste").innerHTML = `<div class="st-err">${esc(e)}</div>`;
    return null;
  }
  if (gen !== stageGen) return s;
  $("#od-summe").innerHTML = `<b>${fmtB(s.bytes)}</b> · ${Number(s.dateien).toLocaleString("de-DE")} Dateien${s.unvollstaendig ? " · <i>noch nicht alles gezählt</i>" : ""}${s.gesperrt ? ` · ${s.gesperrt} Ordner gesperrt` : ""}`;
  const max = Math.max(1, ...arr(s.kinder).map((k) => k.bytes));
  const zeile = (k, mitBalken) => `<div class="od-zeile${k.ordner ? " ordner" : ""}" data-p="${esc(k.pfad)}">
      <span class="od-icon">${k.ordner ? "▸" : "·"}</span>
      <div class="od-mitte"><div class="od-name"><span>${esc(mitBalken ? k.name : k.pfad)}</span><b>${fmtB(k.bytes)}</b></div>
        ${mitBalken ? `<div class="st-htrack"><div class="st-hfill" data-w="${((k.bytes / max) * 100).toFixed(1)}%"></div></div>` : ""}
        <div class="od-sub">${s.bytes ? `${((k.bytes / s.bytes) * 100).toFixed(k.bytes / s.bytes < 0.01 ? 1 : 0)} % · ` : ""}${fmtAlter(k.alter_tage)}</div></div>
      ${k.geschuetzt ? `<span class="od-schloss" title="Gehört zu Windows/Programmen – lasse ich stehen">🔒</span>` : `<button type="button" class="od-weg" title="In den Papierkorb">🗑</button>`}</div>`;
  const kinder = arr(s.kinder);
  $("#od-liste").innerHTML = kinder.length ? kinder.map((k) => zeile(k, true)).join("") : `<div class="st-wait">Leer.</div>`;
  const gross = arr(s.groesste).slice(0, 15);
  $("#od-gross").innerHTML = `<h5>Größte Dateien</h5>` + (gross.length ? gross.map((k) => zeile(k, false)).join("") : `<div class="st-wait">Keine.</div>`);
  stageBody.querySelectorAll(".od-zeile").forEach((z) => {
    const p = z.dataset.p;
    if (z.classList.contains("ordner")) z.querySelector(".od-mitte").onclick = () => showOrdner(p);
    const weg = z.querySelector(".od-weg");
    if (!weg) return;
    weg.onclick = (ev) => {
      ev.stopPropagation();
      if (z.querySelector(".od-frage")) return;
      const f = document.createElement("div"); f.className = "od-frage";
      f.innerHTML = `In den Papierkorb? <button type="button" class="ja">Ja</button><button type="button" class="nein">Nein</button>`;
      z.append(f);
      f.querySelector(".nein").onclick = (e2) => { e2.stopPropagation(); f.remove(); };
      f.querySelector(".ja").onclick = async (e2) => {
        e2.stopPropagation();
        f.textContent = "…";
        try {
          const r = await invoke("in_papierkorb", { pfade: [p] });
          if (arr(r.ok).length) {
            toast(`Im Papierkorb – ${r.frei} (frei, sobald der Papierkorb geleert ist)`, 5000);
            z.classList.add("od-weg-anim");
            setTimeout(() => { if (gen === stageGen) showOrdner(ordnerPfad); }, 700);
          } else { f.textContent = arr(r.fehler)[0] || "Ging nicht."; }
        } catch (e) { f.textContent = String(e); }
      };
    };
  });
  nextFrame().then(() => growSegments(stageBody));
  return s;
}

function renderInhalt(drives, inh) {
  const spiele = arr(inh.spiele), ordner = arr(inh.ordner), progs = arr(inh.programme);
  const KAT = [
    { key: "spiele", name: "Spiele", farbe: "#9d8cff" },
    { key: "programme", name: "Programme", farbe: "#ffc56b" },
    { key: "ordner", name: "Deine Ordner", farbe: "#7fe8ff" },
    { key: "rest", name: "Windows & Rest", farbe: "rgba(233,243,255,0.28)" },
  ];
  const panel = $("#st-inhalt");
  let html = `<h5>Was liegt wo</h5><div class="st-legend">${KAT.map((k) => `<span><i style="background:${k.farbe}"></i>${k.name}</span>`).join("")}<span><i class="frei"></i>frei</span></div>`;
  for (const d of drives) {
    const L = String(d.buchstabe).toUpperCase();
    const sum = (a) => a.filter((x) => String(x.laufwerk).toUpperCase() === L).reduce((s, x) => s + (Number(x.gb) || 0), 0);
    const used = Math.max(0, d.groesse_gb - d.frei_gb);
    const teile = { spiele: sum(spiele), programme: sum(progs), ordner: sum(ordner) };
    // Gemessenes kann nie mehr sein als belegt; der Rest ist Windows/System/Sonstiges (ehrlich so benannt)
    const known = teile.spiele + teile.programme + teile.ordner;
    if (known > used && known > 0) { const k = used / known; for (const x in teile) teile[x] *= k; }
    teile.rest = Math.max(0, used - (teile.spiele + teile.programme + teile.ordner));
    const segs = KAT.map((k) => {
      const w = d.groesse_gb ? (teile[k.key] / d.groesse_gb) * 100 : 0;
      return w < 0.2 ? "" : `<div class="st-seg" data-w="${w.toFixed(2)}%" style="background:${k.farbe}" title="${k.name}: ${gb(teile[k.key])}"></div>`;
    }).join("");
    const top = ordner.filter((o) => String(o.laufwerk).toUpperCase() === L && o.gb >= 0.5).sort((a, b) => b.gb - a.gb).slice(0, 4);
    html += `<div class="st-bar-row"><div class="st-bar-head"><b>${esc(L)}:</b> ${esc(d.typ === "?" ? "" : d.typ)} <span>${gb(used)} belegt</span></div>
      <div class="st-stack">${segs}</div>
      <div class="st-bar-sub">${KAT.filter((k) => teile[k.key] >= 0.5).map((k) => `${k.name} ${gb(teile[k.key])}`).join(" · ")}${top.length ? `<br>Ordner: ${top.map((o) => `${esc(o.name)} ${gb(o.gb)}`).join(", ")}` : ""}</div></div>`;
  }
  panel.innerHTML = html;
  const g = $("#st-games");
  const top = spiele.filter((s) => s.gb > 0).slice(0, 10);
  if (!top.length) g.innerHTML = `<h5>Größte Spiele</h5><div class="st-wait">Keine Steam-Spiele gefunden.</div>`;
  else {
    const max = top[0].gb || 1;
    g.innerHTML = `<h5>Größte Spiele</h5>` + top.map((s) => {
      const d = drives.find((x) => String(x.buchstabe).toUpperCase() === String(s.laufwerk).toUpperCase());
      return `<div class="st-hbar"><div class="st-hlabel"><span>${esc(s.name)}</span><b>${gb(s.gb)}</b></div>
        <div class="st-htrack"><div class="st-hfill" data-w="${((s.gb / max) * 100).toFixed(1)}%"></div></div>
        <div class="st-hsub">${esc(s.laufwerk)}: ${d ? esc(d.typ === "?" ? "" : d.typ) : ""}</div></div>`;
    }).join("");
  }
  nextFrame().then(() => growSegments(stageBody));
}

// ---------------------------------------------------------------- Wetter-Karte
const RX_WX_REGION = /deutschland|bundesweit|österreich|oesterreich|schweiz|italien|europa|überall|ueberall|landkarte|karte|ganz(en)? (land|südtirol|suedtirol)/i;
let wetterKarteLetzte = null;

function wxIcon(code) {
  const cloud = '<path d="M7 18h10a4 4 0 0 0 .6-7.95A6 6 0 0 0 6.2 11 3.6 3.6 0 0 0 7 18z"/>';
  if (code === 0) return '<svg viewBox="0 0 24 24" class="wxi sun"><circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2.2M12 19.3v2.2M2.5 12h2.2M19.3 12h2.2M5.3 5.3l1.6 1.6M17.1 17.1l1.6 1.6M5.3 18.7l1.6-1.6M17.1 6.9l1.6-1.6"/></svg>';
  if (code <= 2) return '<svg viewBox="0 0 24 24" class="wxi part"><circle cx="8.5" cy="8" r="3" class="s"/><path class="s" d="M8.5 2.6v1.2M3.1 8h1.2M4.7 4.2l.9.9M12.3 4.2l-.9.9"/><path d="M9 19h8.5a3.4 3.4 0 0 0 .5-6.75 5 5 0 0 0-9.6 1.3A2.8 2.8 0 0 0 9 19z"/></svg>';
  if (code === 45 || code === 48) return '<svg viewBox="0 0 24 24" class="wxi fog"><path d="M4 9h16M3 13h18M5 17h14"/></svg>';
  if (code >= 95) return `<svg viewBox="0 0 24 24" class="wxi storm">${cloud}<path class="b" d="M12.5 13.5l-2 3.5h3l-2 3.5"/></svg>`;
  if ((code >= 71 && code <= 77) || code === 85 || code === 86) return `<svg viewBox="0 0 24 24" class="wxi snow">${cloud}<path d="M9 21h.01M12 22.5h.01M15 21h.01"/></svg>`;
  if ((code >= 51 && code <= 67) || (code >= 80 && code <= 82)) return `<svg viewBox="0 0 24 24" class="wxi rain">${cloud}<path d="M9 20l-.8 2M12.5 20l-.8 2M16 20l-.8 2"/></svg>`;
  return `<svg viewBox="0 0 24 24" class="wxi cloud">${cloud}</svg>`;
}
// Temperatur → Farbe: kalt blau, mild türkis/grün, warm gelb, heiß orange-rot
function tempColor(t) {
  const stops = [[-10, [120, 160, 255]], [0, [127, 232, 255]], [10, [107, 255, 176]], [20, [255, 205, 110]], [30, [255, 120, 90]]];
  if (t <= stops[0][0]) return `rgb(${stops[0][1]})`;
  for (let i = 1; i < stops.length; i++) {
    if (t <= stops[i][0]) {
      const [a, ca] = stops[i - 1], [b, cb] = stops[i], k = (t - a) / (b - a);
      return `rgb(${ca.map((v, j) => Math.round(v + (cb[j] - v) * k)).join(",")})`;
    }
  }
  return `rgb(${stops[stops.length - 1][1]})`;
}
function pointInPoly(lon, lat, poly) {
  let inside = false;
  for (let i = 0, j = poly.length - 2; i < poly.length; j = i, i += 2) {
    const xi = poly[i], yi = poly[i + 1], xj = poly[j], yj = poly[j + 1];
    if ((yi > lat) !== (yj > lat) && lon < ((xj - xi) * (lat - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}

async function showWetterKarte(text) {
  if (stageFresh("wetterkarte")) return wetterKarteLetzte;
  const gen = openStage("wetterkarte", "WETTER // KARTE");
  stageBody.innerHTML = `<div class="st-map" id="st-map"><div class="st-wait"><span class="st-spin"></span>Ich hole das Wetter …</div></div><aside class="st-wxside" id="st-wxside"></aside>`;
  let k;
  try { k = await invoke("wetter_karte", { region: text || "deutschland" }); } catch (e) { k = null; }
  if (gen !== stageGen) return k;
  wetterKarteLetzte = k;
  if (!k || !arr(k.staedte).length) {
    $("#st-map").innerHTML = `<div class="st-err">Das Wetter kam gerade nicht an (kein Internet oder open-meteo hakt). Versuch es gleich nochmal.</div>`;
    return k;
  }
  stageLabel.textContent = `WETTER // ${String(k.titel).toUpperCase()}`;
  drawWetterKarte(k);
  return k;
}

function drawWetterKarte(k) {
  const map = $("#st-map");
  const W = map.clientWidth || 900, H = map.clientHeight || 600;
  const [lo0, la0, lo1, la1] = k.bbox;
  const kx = Math.cos((((la0 + la1) / 2) * Math.PI) / 180);
  const pad = 40;
  const s = Math.min((W - pad * 2) / ((lo1 - lo0) * kx), (H - pad * 2) / (la1 - la0));
  const ox = (W - (lo1 - lo0) * kx * s) / 2, oy = (H - (la1 - la0) * s) / 2;
  const P = (lon, lat) => [ox + (lon - lo0) * kx * s, oy + (la1 - lat) * s];
  const world = window.WORLD || [];
  const m = 3; // etwas Rand, damit Nachbarländer angeschnitten sichtbar sind
  let land = "", heim = "";
  for (const poly of world) {
    let minx = 1e9, maxx = -1e9, miny = 1e9, maxy = -1e9;
    for (let i = 0; i < poly.length; i += 2) { minx = Math.min(minx, poly[i]); maxx = Math.max(maxx, poly[i]); miny = Math.min(miny, poly[i + 1]); maxy = Math.max(maxy, poly[i + 1]); }
    if (maxx < lo0 - m || minx > lo1 + m || maxy < la0 - m || miny > la1 + m) continue;
    let d = "";
    for (let i = 0; i < poly.length; i += 2) { const [x, y] = P(poly[i], poly[i + 1]); d += `${i ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`; }
    d += "Z";
    if (k.region !== "europa" && pointInPoly(k.kern[0], k.kern[1], poly)) heim += `<path d="${d}"/>`;
    else land += `<path d="${d}"/>`;
  }
  const staedte = arr(k.staedte);
  // Liegen zwei Städte zu dicht (Düsseldorf/Köln), kommt das Schild der zweiten unter den Punkt
  const placed = [];
  const pins = staedte.map((c, i) => {
    const [x, y] = P(c.lon, c.lat);
    const below = placed.some(([px, py]) => Math.abs(px - x) < 70 && y - py < 62 && y - py > -62 && py <= y);
    placed.push([x, y]);
    const fy = below ? 6 : -64;
    return `<g class="st-pin" style="animation-delay:${200 + i * 55}ms" transform="translate(${x.toFixed(1)} ${y.toFixed(1)})">
      <circle r="3" class="dot" fill="${tempColor(c.temp)}"/>
      <foreignObject x="-50" y="${fy}" width="100" height="60"><div class="st-wxpin" style="--t:${tempColor(c.temp)}">${wxIcon(c.code)}<b>${fmt(c.temp)}°</b><span>${esc(c.name)}</span></div></foreignObject></g>`;
  }).join("");
  map.innerHTML = `<svg class="st-mapsvg" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}">
    <g class="st-land">${land}</g><g class="st-heim">${heim}</g>${pins}</svg>`;
  // Seitenleiste: Extreme + Liste
  const byT = [...staedte].sort((a, b) => b.temp - a.temp);
  const nass = staedte.filter((c) => /Regen|Niesel|Gewitter|Schnee/.test(c.text));
  const side = $("#st-wxside");
  side.innerHTML = `<h5>${esc(k.titel)} · jetzt</h5>
    <div class="st-ext"><div><span>Am wärmsten</span><b style="color:${tempColor(byT[0].temp)}">${fmt(byT[0].temp)}°</b><em>${esc(byT[0].name)}</em></div>
    <div><span>Am kältesten</span><b style="color:${tempColor(byT[byT.length - 1].temp)}">${fmt(byT[byT.length - 1].temp)}°</b><em>${esc(byT[byT.length - 1].name)}</em></div></div>
    <div class="st-nass">${nass.length ? `Nass: ${nass.map((c) => esc(c.name)).join(", ")}` : "Nirgends Regen oder Schnee gerade."}</div>
    <div class="st-wxlist">${byT.map((c, i) => `<div class="st-wxrow" style="animation-delay:${300 + i * 40}ms">${wxIcon(c.code)}<span>${esc(c.name)}</span><em>${esc(c.text)}</em><b style="color:${tempColor(c.temp)}">${fmt(c.temp)}°</b></div>`).join("")}</div>`;
}
window.addEventListener("resize", () => { if (stageKind === "wetterkarte" && wetterKarteLetzte && arr(wetterKarteLetzte.staedte).length) drawWetterKarte(wetterKarteLetzte); });

// ---------------------------------------------------------------- Beliebiges Diagramm (von der KI, live)
async function showDiagramm(card) {
  const d = card.daten || {};
  const werte = arr(d.werte).map((w) => ({ name: String(w.name ?? ""), wert: Number(w.wert) || 0 })).slice(0, 24);
  if (!werte.length) return;
  const gen = openStage("diagramm", `DIAGRAMM // ${String(card.title || "").toUpperCase()}`);
  const einheit = d.einheit ? ` ${d.einheit}` : "";
  const art = /torte|kuchen|pie|donut|kreis/i.test(d.art) ? "torte" : /linie|verlauf|line/i.test(d.art) ? "linie" : "balken";
  let html = `<div class="st-chart"><h3>${esc(card.title || "")}</h3>`;
  if (art === "torte") {
    const sum = werte.reduce((s, w) => s + Math.max(0, w.wert), 0) || 1;
    html += `<div class="st-pie">${donutSvg(werte.map((w, i) => ({ wert: Math.max(0, w.wert) / sum, farbe: PALETTE[i % PALETTE.length] })), 300, 46)}
      <div class="st-legend col">${werte.map((w, i) => `<span><i style="background:${PALETTE[i % PALETTE.length]}"></i>${esc(w.name)} <b>${fmt(w.wert, w.wert % 1 ? 1 : 0)}${esc(einheit)}</b> <em>${fmt((Math.max(0, w.wert) / sum) * 100)} %</em></span>`).join("")}</div></div>`;
  } else if (art === "linie") {
    const W = 900, H = 380, min = Math.min(...werte.map((w) => w.wert)), max = Math.max(...werte.map((w) => w.wert));
    const sp = max - min || 1, X = (i) => 40 + (i * (W - 80)) / Math.max(1, werte.length - 1), Y = (v) => H - 40 - ((v - min) / sp) * (H - 90);
    const pts = werte.map((w, i) => `${X(i).toFixed(1)},${Y(w.wert).toFixed(1)}`).join(" ");
    html += `<svg class="st-line" viewBox="0 0 ${W} ${H}"><polyline points="${pts}" pathLength="1"/>
      ${werte.map((w, i) => `<g style="animation-delay:${400 + i * 60}ms" class="st-lpt"><circle cx="${X(i)}" cy="${Y(w.wert)}" r="4"/><text x="${X(i)}" y="${Y(w.wert) - 12}">${fmt(w.wert, w.wert % 1 ? 1 : 0)}</text><text class="lx" x="${X(i)}" y="${H - 12}">${esc(w.name)}</text></g>`).join("")}</svg>`;
  } else {
    const max = Math.max(...werte.map((w) => Math.abs(w.wert))) || 1;
    html += werte.map((w, i) => `<div class="st-hbar big"><div class="st-hlabel"><span>${esc(w.name)}</span><b>${fmt(w.wert, w.wert % 1 ? 1 : 0)}${esc(einheit)}</b></div>
      <div class="st-htrack"><div class="st-hfill" style="background:${PALETTE[i % PALETTE.length]}" data-w="${((Math.abs(w.wert) / max) * 100).toFixed(1)}%"></div></div></div>`).join("");
  }
  stageBody.innerHTML = html + "</div>";
  await nextFrame();
  if (gen === stageGen) growSegments(stageBody);
}

// ---------------------------------------------------------------- Finanzen: die Diagramme aus SEINEM Cockpit
// Das Cockpit legt beim Klick auf „An Nova geben“ seine fertig gezeichneten Diagramme (Monats-Ring, 6 Monate,
// Verteilung) samt eigenem Stil mit in die Datei. Hier werden genau die gezeigt – im Schatten-DOM, damit sich
// sein Stil und Novas Stil nicht beißen. Skripte/Event-Attribute werden vorher entfernt.
const ohneSkript = (h) => String(h || "").replace(/<script[\s\S]*?<\/script>/gi, "").replace(/\son\w+\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, "").replace(/javascript:/gi, "");
let finanzAm = 0;
async function showFinanzen() {
  if (stageFresh("finanzen") || Date.now() - finanzAm < 4000) return;
  finanzAm = Date.now();
  let d = null;
  try { d = await invoke("finanzen_ansicht"); } catch {}
  if (!d || !d.ansicht || !d.ansicht.dial) return; // alte Datei ohne Diagramme: dann erzählt Nova nur
  const gen = openStage("finanzen", "FINANZEN // DEIN COCKPIT");
  const a = d.auswertung || {}, st = a.status || {};
  const host = document.createElement("div");
  host.className = "st-fin";
  host.setAttribute("data-theme", "dark");
  stageBody.appendChild(host);
  const root = host.attachShadow({ mode: "open" });
  const css = String(d.ansicht.css || "").replace(/:root/g, ":host");
  const lvl = (l) => (["bad", "warn", "good"].includes(l) ? l : "");
  const rat = arr(a.rat).slice(0, 5).map((r) => `<div class="a ${lvl(r.lvl)}"><div class="k"></div><div>${esc(r.t)}</div></div>`).join("");
  const hin = arr(a.hinweise).slice(0, 4).map((x) => `<div class="al"><span class="pill ${x.art === "stop" ? "bad" : x.art === "ziel" ? "good" : "warn"}">${esc(x.art === "stop" ? "Stop" : x.art === "ziel" ? "Ziel" : "News")}</span><div><b>${esc(x.symbol)}</b> – ${esc(x.text)}</div></div>`).join("");
  const stand = d.erstellt ? new Date(d.erstellt).toLocaleString("de-DE", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" }) : "";
  root.innerHTML = `<style>${css}</style><style>
    :host{display:block;color:var(--fg);font-family:var(--body);font-size:15px;line-height:1.5;background:transparent}
    .fg{display:grid;gap:16px;grid-template-columns:minmax(300px,1fr) minmax(340px,1.3fr);max-width:1180px;margin:0 auto}
    .fg > *{min-width:0}.col{display:grid;gap:16px;align-content:start}
    @media (max-width:900px){.fg{grid-template-columns:1fr}}
    .stand{color:var(--muted);font-size:.75rem;text-align:right;margin-top:4px}
  </style>
  <div class="fg">
    <div class="col">
      <div class="card hero"><div class="statusline"><div class="eyebrow">Dieser Monat</div>${st.w ? `<div class="badge" style="--h:var(--fg)"><span class="be">${esc(st.e)}</span><span>${esc(st.w)}</span></div>` : ""}</div>
        ${ohneSkript(d.ansicht.dial)}${st.t ? `<div class="sub" style="text-align:center">${esc(st.t)}</div>` : ""}</div>
      ${rat ? `<div class="card"><h3 style="margin-bottom:10px">Was jetzt zählt</h3><div class="advice">${rat}</div></div>` : ""}
      ${hin ? `<div class="alertbox"><h3 style="color:var(--warn)">Hinweise zu deinen Positionen</h3>${hin}</div>` : ""}
    </div>
    <div class="col">
      ${d.ansicht.flow ? `<div class="card chartcard"><h3 style="margin-bottom:6px">6 Monate</h3>${ohneSkript(d.ansicht.flow)}</div>` : ""}
      ${d.ansicht.verteilung ? `<div class="card chartcard"><h3 style="margin-bottom:10px">Verteilung</h3>${ohneSkript(d.ansicht.verteilung)}</div>` : ""}
      ${stand ? `<div class="stand">Stand aus deinem Cockpit: ${esc(stand)} · von Hand eingetragen</div>` : ""}
    </div>
  </div>`;
  void gen;
}
window.showFinanzen = showFinanzen;

// ---------------------------------------------------------------- Aktions-Animation
const FX_ICONS = {
  mic: '<svg viewBox="0 0 24 24"><rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M8.5 21h7"/><path class="slash" d="M4 4l16 16"/></svg>',
  headset: '<svg viewBox="0 0 24 24"><path d="M4 15v-3a8 8 0 0 1 16 0v3"/><rect x="3" y="14" width="4" height="6" rx="1.5"/><rect x="17" y="14" width="4" height="6" rx="1.5"/><path class="slash" d="M4 4l16 16"/></svg>',
  clip: '<svg viewBox="0 0 24 24"><rect x="3" y="6" width="13" height="12" rx="2.5"/><path d="M16 10.5l5-3v9l-5-3"/><circle class="rec" cx="9.5" cy="12" r="2.2"/></svg>',
  playpause: '<svg viewBox="0 0 24 24"><path d="M5 6l7 6-7 6z"/><path d="M15 6v12M19 6v12"/></svg>',
  pause: '<svg viewBox="0 0 24 24"><path d="M8 5v14M16 5v14"/></svg>',
  next: '<svg viewBox="0 0 24 24"><path d="M5 6l8 6-8 6z"/><path d="M17 6v12"/></svg>',
  prev: '<svg viewBox="0 0 24 24"><path d="M19 6l-8 6 8 6z"/><path d="M7 6v12"/></svg>',
  lauter: '<svg viewBox="0 0 24 24"><path d="M4 9.5h3.5L12 6v12l-4.5-3.5H4z"/><path d="M15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"/></svg>',
  leiser: '<svg viewBox="0 0 24 24"><path d="M4 9.5h3.5L12 6v12l-4.5-3.5H4z"/><path d="M15.5 9a4 4 0 0 1 0 6"/></svg>',
  chat: '<svg viewBox="0 0 24 24"><path d="M4 5h16v10H9l-5 4z"/><path d="M8 9h8M8 12h5"/></svg>',
  vpn: '<svg viewBox="0 0 24 24"><path d="M12 3l7 3v5c0 4.5-3 8.2-7 10-4-1.8-7-5.5-7-10V6z"/><path d="M9 12l2 2 4-4"/></svg>',
};
let fxTimers = [];
function actionFx(icon, label) {
  const fx = $("#fx");
  if (!fx) return;
  fxTimers.forEach(clearTimeout); fxTimers = [];
  fx.innerHTML = `<div class="fx-btn">${FX_ICONS[icon] || FX_ICONS.playpause}<span class="fx-ring"></span></div><div class="fx-label">${esc(label)}</div>`;
  fx.className = `fx show fx-${icon}`;
  app.classList.add("fx-on");
  const at = (ms, f) => fxTimers.push(setTimeout(f, ms));
  at(380, () => fx.classList.add("press"));
  at(560, () => fx.classList.add("done"));
  at(1350, () => fx.classList.add("out"));
  at(1700, () => { fx.className = "fx"; app.classList.remove("fx-on"); });
}

// ---------------------------------------------------------------- Flug in 3D nachstellen (echte Bahn)
let flugRAF = null, flugLive = null;
async function showFlug(card) {
  const d = card.daten || {};
  const kennung = String(d.kennung || card.text || "").trim();
  if (!kennung) return;
  if (stageFresh("flug") && showFlug.k === kennung) return;
  showFlug.k = kennung;
  const gen = openStage("flug", `FLUG // ${kennung.toUpperCase()}`);
  stageBody.innerHTML = `<canvas id="st-flug"></canvas><aside class="st-flinfo" id="st-flinfo"><div class="st-wait"><span class="st-spin"></span>Ich hole die echte Flugbahn …</div></aside>
    <div class="st-flhint">Ziehen = drehen · Mausrad = zoomen</div>`;
  let f;
  try { f = await invoke("flug_track", { kennung, zeit: d.zeit || null }); } catch (e) {
    if (gen === stageGen) $("#st-flinfo").innerHTML = `<div class="st-err">${esc(e)}</div>`;
    return;
  }
  if (gen !== stageGen || !f || !arr(f.punkte).length) return;
  flugScene(f, gen);
}

function flugScene(f, gen) {
  const cv = $("#st-flug"), c = cv.getContext("2d");
  const pts = f.punkte;
  const lat0 = pts.reduce((s, p) => s + p[1], 0) / pts.length, lon0 = pts.reduce((s, p) => s + p[2], 0) / pts.length;
  const kx = 111.32 * Math.cos((lat0 * Math.PI) / 180);
  const toXZ = (lat, lon) => [(lon - lon0) * kx, -(lat - lat0) * 111.32]; // km
  let ext = 20;
  for (const p of pts) { const [x, z] = toXZ(p[1], p[2]); ext = Math.max(ext, Math.abs(x), Math.abs(z)); }
  const maxAlt = Math.max(500, ...pts.map((p) => p[3]));
  const altK = (ext * 0.55) / (maxAlt / 1000); // Höhe überhöht, damit man den Verlauf sieht
  const P3 = pts.map((p) => { const [x, z] = toXZ(p[1], p[2]); return [x, (p[3] / 1000) * altK, z]; });
  let yaw = 0.6, pitch = 0.55, zoom = 1, drag = null, t0 = performance.now(), spin = true;
  const dur = Math.min(16000, Math.max(6000, pts.length * 40));
  const W = () => cv.clientWidth, H = () => cv.clientHeight;
  function size() { const r = window.devicePixelRatio || 1; cv.width = W() * r; cv.height = H() * r; c.setTransform(r, 0, 0, r, 0, 0); }
  size();
  const proj = ([x, y, z]) => {
    const cy = Math.cos(yaw), sy = Math.sin(yaw), cp = Math.cos(pitch), sp = Math.sin(pitch);
    const X = x * cy - z * sy, Z1 = x * sy + z * cy;
    const Y = y * cp - Z1 * sp, Z = y * sp + Z1 * cp;
    const dist = ext * 3.2 / zoom, k = (Math.min(W(), H()) * 0.9) / (dist + Z);
    return [W() * 0.42 + X * k * 1.1, H() * 0.58 - Y * k * 1.1, Z];
  };
  // Landesgrenzen/Küsten aus world.js als Boden
  const land = [];
  const mDeg = (ext / 111) * 1.6 + 0.5;
  for (const poly of window.WORLD || []) {
    let x0 = 1e9, x1 = -1e9, y0 = 1e9, y1 = -1e9;
    for (let i = 0; i < poly.length; i += 2) { x0 = Math.min(x0, poly[i]); x1 = Math.max(x1, poly[i]); y0 = Math.min(y0, poly[i + 1]); y1 = Math.max(y1, poly[i + 1]); }
    const mLon = mDeg / Math.cos((lat0 * Math.PI) / 180);
    if (x1 < lon0 - mLon || x0 > lon0 + mLon || y1 < lat0 - mDeg || y0 > lat0 + mDeg) continue;
    const seg = [];
    for (let i = 0; i < poly.length; i += 2) { const [x, z] = toXZ(poly[i + 1], poly[i]); seg.push([x, 0, z]); }
    land.push(seg);
  }
  const altCol = (a) => { const k = Math.min(1, a / maxAlt); return `rgb(${Math.round(255 - k * 128)},${Math.round(150 + k * 82)},${Math.round(110 + k * 145)})`; };
  const fmtT = (t) => new Date(t * 1000).toLocaleTimeString("de-DE", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const info = $("#st-flinfo");
  const maxA = Math.max(...pts.map((p) => p[3]));
  info.innerHTML = `<h5>${esc(f.callsign || f.kennung)} · ${esc(f.icao24)}</h5>
    <div class="st-ext"><div><span>Höhe jetzt</span><b id="fl-alt">–</b><em id="fl-zeit">–</em></div><div><span>Höchste Höhe</span><b>${fmt(maxA)}<small> m</small></b><em>${fmt(maxA / 0.3048)} ft</em></div></div>
    <div class="st-nass">${pts.length} echte Messpunkte${pts.length > 1 ? ` · ${fmtT(pts[0][0])} bis ${fmtT(pts[pts.length - 1][0])}` : ""}<br>Quelle: ${esc(f.quelle)}${f.live ? " · wächst live mit" : ""}</div>
    <div class="st-flbar"><div id="fl-prog"></div></div>`;
  cv.onmousedown = (e) => { drag = { x: e.clientX, y: e.clientY, yaw, pitch }; spin = false; };
  window.addEventListener("mouseup", () => { drag = null; });
  cv.onmousemove = (e) => { if (!drag) return; yaw = drag.yaw + (e.clientX - drag.x) * 0.008; pitch = Math.max(0.08, Math.min(1.45, drag.pitch + (e.clientY - drag.y) * 0.006)); };
  cv.onwheel = (e) => { e.preventDefault(); zoom = Math.max(0.5, Math.min(4, zoom * (e.deltaY < 0 ? 1.12 : 0.89))); };
  if (flugRAF) cancelAnimationFrame(flugRAF);
  if (flugLive) clearInterval(flugLive);
  if (f.live) flugLive = setInterval(async () => {
    if (gen !== stageGen) { clearInterval(flugLive); return; }
    const n = await invoke("flug_track", { kennung: f.kennung, zeit: null }).catch(() => null);
    const p = n && arr(n.punkte)[0];
    if (p && p[0] > pts[pts.length - 1][0]) { pts.push(p); const [x, z] = toXZ(p[1], p[2]); P3.push([x, (p[3] / 1000) * altK, z]); }
  }, 10000);
  function frame(now) {
    if (gen !== stageGen || !cv.isConnected) { flugRAF = null; return; }
    if (cv.clientWidth && Math.abs(cv.width / (window.devicePixelRatio || 1) - W()) > 2) size();
    if (spin) yaw += 0.0012;
    c.clearRect(0, 0, W(), H());
    // Bodengitter
    const step = Math.pow(10, Math.floor(Math.log10(ext / 2)));
    c.lineWidth = 1; c.strokeStyle = "rgba(127,232,255,0.06)";
    for (let g = -Math.ceil(ext * 1.4 / step) * step; g <= ext * 1.4; g += step) {
      for (const [a, b] of [[[g, 0, -ext * 1.4], [g, 0, ext * 1.4]], [[-ext * 1.4, 0, g], [ext * 1.4, 0, g]]]) {
        const A = proj(a), B = proj(b); c.beginPath(); c.moveTo(A[0], A[1]); c.lineTo(B[0], B[1]); c.stroke();
      }
    }
    c.strokeStyle = "rgba(127,232,255,0.35)"; c.lineWidth = 1.2;
    for (const seg of land) {
      c.beginPath();
      let pen = false;
      for (const p of seg) {
        if (Math.abs(p[0]) > ext * 1.4 || Math.abs(p[2]) > ext * 1.4) { pen = false; continue; }
        const q = proj(p);
        if (pen) c.lineTo(q[0], q[1]); else c.moveTo(q[0], q[1]);
        pen = true;
      }
      c.stroke();
    }
    // Abspielkopf
    const k = f.live ? 1 : Math.min(1, ((now - t0) % (dur + 2500)) / dur);
    const tEnd = pts[0][0] + (pts[pts.length - 1][0] - pts[0][0]) * k;
    let n = pts.findIndex((p) => p[0] > tEnd); if (n < 0) n = pts.length;
    // Schatten am Boden + Vorhang
    c.strokeStyle = "rgba(0,0,0,0.5)"; c.lineWidth = 2; c.beginPath();
    for (let i = 0; i < n; i++) { const q = proj([P3[i][0], 0, P3[i][2]]); i ? c.lineTo(q[0], q[1]) : c.moveTo(q[0], q[1]); }
    c.stroke();
    const every = Math.max(1, Math.floor(pts.length / 70));
    c.lineWidth = 1;
    for (let i = 0; i < n; i += every) { const a = proj(P3[i]), b = proj([P3[i][0], 0, P3[i][2]]); c.strokeStyle = "rgba(127,232,255,0.08)"; c.beginPath(); c.moveTo(a[0], a[1]); c.lineTo(b[0], b[1]); c.stroke(); }
    // Bahn, nach Höhe gefärbt
    c.lineWidth = 2.6; c.shadowColor = "rgba(127,232,255,0.6)"; c.shadowBlur = 8;
    for (let i = 1; i < n; i++) { const a = proj(P3[i - 1]), b = proj(P3[i]); c.strokeStyle = altCol(pts[i][3]); c.beginPath(); c.moveTo(a[0], a[1]); c.lineTo(b[0], b[1]); c.stroke(); }
    c.shadowBlur = 0;
    // Flugzeug
    const i = Math.max(0, n - 1), q = proj(P3[i]);
    const nx = proj(P3[Math.min(P3.length - 1, i + 1)]), pv = proj(P3[Math.max(0, i - 1)]);
    const ang = Math.atan2(nx[1] - pv[1], nx[0] - pv[0]) || 0;
    c.save(); c.translate(q[0], q[1]); c.rotate(ang);
    c.fillStyle = "#ffffff"; c.shadowColor = "#7fe8ff"; c.shadowBlur = 14;
    c.beginPath(); c.moveTo(11, 0); c.lineTo(-7, -7); c.lineTo(-3, 0); c.lineTo(-7, 7); c.closePath(); c.fill();
    c.restore();
    // Start/Ende markieren
    const s0 = proj(P3[0]); c.fillStyle = "#6bffb0"; c.beginPath(); c.arc(s0[0], s0[1], 4, 0, 7); c.fill();
    if (k >= 1 && !f.live) { const e = proj(P3[P3.length - 1]); c.strokeStyle = "#ff6b84"; c.lineWidth = 2; c.beginPath(); c.arc(e[0], e[1], 7 + Math.sin(now / 200) * 2, 0, 7); c.stroke(); }
    const altEl = $("#fl-alt"); if (altEl) altEl.textContent = `${fmt(pts[i][3])} m`;
    const ze = $("#fl-zeit"); if (ze) ze.textContent = fmtT(pts[i][0]);
    const pr = $("#fl-prog"); if (pr) pr.style.width = `${k * 100}%`;
    flugRAF = requestAnimationFrame(frame);
  }
  flugRAF = requestAnimationFrame(frame);
}

// ---------------------------------------------------------------------------
// Google-Karte groß auf der Bühne: Straßen, Satellit, Street View (ohne Schlüssel über die Google-Einbettung)
// ---------------------------------------------------------------------------
// Lage der offenen Karte – damit „zoom rein/raus“, „dreh dich“, „Street View“ per Stimme gehen
let kmLage = null;
// Google-Maps-Schlüssel (optional) → echtes 3D + offizielles Street View/Route; ohne Schlüssel die freie Einbettung
let kmKey = null;
async function kmSchluessel() { if (kmKey === null) { try { kmKey = (await invoke("karten_zugang")) || ""; } catch { kmKey = ""; } } return kmKey; }
// CesiumJS (Apache-2.0) – echter 3D-Globus in Nova: mit Google-Schlüssel fotorealistische 3D-Städte,
// ohne Schlüssel Esri-Satellitenbild auf der Kugel. Liegt im Programm (vendor/cesium), lädt erst bei Bedarf.
let cesiumLaden = null;
function cesiumBibliothek() {
  if (window.Cesium) return Promise.resolve(window.Cesium);
  if (cesiumLaden) return cesiumLaden;
  window.CESIUM_BASE_URL = "vendor/cesium/";
  cesiumLaden = new Promise((ok, fehler) => {
    const css = document.createElement("link"); css.rel = "stylesheet"; css.href = "vendor/cesium/Widgets/widgets.css";
    document.head.append(css);
    const sc = document.createElement("script"); sc.src = "vendor/cesium/Cesium.js";
    sc.onload = () => (window.Cesium ? ok(window.Cesium) : fehler(new Error("3D-Globus fehlt")));
    sc.onerror = () => { cesiumLaden = null; fehler(new Error("3D-Globus lädt nicht")); };
    document.head.append(sc);
  });
  return cesiumLaden;
}
/** Von weitem bläulich, beim Reinzoomen echte Farben wie bei Google Maps: Das Satellitenbild wird mit der
 *  Kamerahöhe (über ~4000 km blau, unter ~200 km echt) entsättigt und durchsichtig über tiefes Blau gelegt. */
function c3Blaustich(C, viewer, sat) {
  if (!sat) return;
  const blau = C.Color.fromCssColorString("#1550a0");
  viewer.scene.globe.baseColor = blau;
  const atm = viewer.scene.skyAtmosphere;
  let letzt = -1;
  const anpassen = () => {
    const h = viewer.camera.positionCartographic.height;
    let t = (Math.log10(Math.max(1, h)) - 5.3) / (6.6 - 5.3);
    t = Math.max(0, Math.min(1, t)); t = t * t * (3 - 2 * t);
    if (Math.abs(t - letzt) < 0.003) return;
    letzt = t;
    sat.alpha = 1 - 0.6 * t;
    sat.saturation = 1.18 - 1.1 * t;    // nah etwas kräftiger als das Original (Google-Look), weit fast grau
    sat.brightness = 1.04 - 0.04 * t;
    sat.contrast = 1.06 + 0.1 * t;
    if (atm) { atm.hueShift = 0.04 * t; atm.saturationShift = 0.1 * t; }
    // der helle Dunst über dem Boden würde das Blau von weitem ausbleichen
    viewer.scene.globe.showGroundAtmosphere = t < 0.35;
    viewer.scene.requestRender();
  };
  viewer.scene.preRender.addEventListener(anpassen);
  viewer.camera.changed.addEventListener(anpassen);
  anpassen();
}
window.c3Blaustich = c3Blaustich;
function c3Weg() { try { if (kmLage && kmLage.c3) { kmLage.c3.viewer.destroy(); kmLage.c3 = null; } } catch {} }
/** Baut den Cesium-Globus in `el`. Liefert { viewer, C, google } */
async function c3Bauen(el, key) {
  const C = await cesiumBibliothek();
  C.Ion.defaultAccessToken = ""; // kein Cesium-ion-Konto
  const viewer = new C.Viewer(el, {
    baseLayer: false, baseLayerPicker: false, geocoder: false, homeButton: false, sceneModePicker: false,
    navigationHelpButton: false, animation: false, timeline: false, fullscreenButton: false, infoBox: false,
    selectionIndicator: false, terrainProvider: new C.EllipsoidTerrainProvider(), requestRenderMode: true,
    maximumRenderTimeChange: Infinity,
  });
  viewer.scene.globe.baseColor = C.Color.fromCssColorString("#06121c");
  viewer.scene.backgroundColor = C.Color.fromCssColorString("#02060a");
  viewer.scene.globe.enableLighting = false;
  let google = false;
  if (key) {
    try {
      const tiles = await C.createGooglePhotorealistic3DTileset({ key }, { cacheBytes: 256 * 1024 * 1024, maximumCacheOverflowBytes: 128 * 1024 * 1024 });
      viewer.scene.primitives.add(tiles);
      viewer.scene.globe.show = false;
      google = true;
    } catch (e) { console.warn("Google 3D:", e); }
  }
  if (!google) {
    const sat = viewer.imageryLayers.addImageryProvider(new C.UrlTemplateImageryProvider({
      url: "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}",
      maximumLevel: 19, credit: "Esri, Maxar, Earthstar Geographics",
    }));
    c3Blaustich(C, viewer, sat);
    viewer.imageryLayers.addImageryProvider(new C.UrlTemplateImageryProvider({
      url: "https://server.arcgisonline.com/ArcGIS/rest/services/Reference/World_Boundaries_and_Places/MapServer/tile/{z}/{y}/{x}",
      maximumLevel: 19, credit: "Esri",
    }));
  }
  return { viewer, C, google };
}
/** Bodenhöhe (bei Google-3D wichtig, sonst steckt die Kamera im Berg) – höchstens 4 s warten */
async function c3Hoehe(c3, lat, lon) {
  if (!c3.google) return 0;
  try {
    const p = c3.viewer.scene.sampleHeightMostDetailed([c3.C.Cartographic.fromDegrees(lon, lat)]);
    const r = await Promise.race([p, new Promise((ok) => setTimeout(() => ok(null), 4000))]);
    const h = r && r[0] && r[0].height;
    return Number.isFinite(h) ? h : 0;
  } catch { return 0; }
}
/** Kamera kreist um c3.ziel (lat, lon, h) mit Abstand/Blickwinkel */
function c3Fliegen(c3, dauer = 1.6) {
  const { C, viewer, ziel } = c3;
  const mitte = C.Cartesian3.fromDegrees(ziel.lon, ziel.lat, ziel.h || 0);
  viewer.camera.flyToBoundingSphere(new C.BoundingSphere(mitte, 1), {
    offset: new C.HeadingPitchRange(C.Math.toRadians(ziel.heading || 0), C.Math.toRadians(-(ziel.neigung || 35)), ziel.range),
    duration: dauer,
  });
  viewer.scene.requestRender();
}
/** Weg als leuchtende Linie auf den Boden legen und alles ins Bild holen */
function c3Weg_zeichnen(c3, r) {
  const { C, viewer } = c3;
  if (!r || !Array.isArray(r.linie) || r.linie.length < 2 || c3.wegDa) return;
  c3.wegDa = true;
  const pos = r.linie.map(([la, lo]) => C.Cartesian3.fromDegrees(lo, la));
  viewer.entities.add({ polyline: { positions: pos, width: 7, clampToGround: true, material: new C.PolylineGlowMaterialProperty({ glowPower: 0.25, color: C.Color.fromCssColorString("#38e1ff") }) } });
  for (const [g, farbe] of [[r.von_geo, "#7dff9a"], [r.nach_geo, "#ff5d6c"]]) {
    if (!g) continue;
    viewer.entities.add({ position: C.Cartesian3.fromDegrees(g[1], g[0]), point: { pixelSize: 13, color: C.Color.fromCssColorString(farbe), outlineColor: C.Color.WHITE, outlineWidth: 2, heightReference: C.HeightReference.CLAMP_TO_GROUND, disableDepthTestDistance: Number.POSITIVE_INFINITY } });
  }
  const kugel = C.BoundingSphere.fromPoints(pos);
  viewer.camera.flyToBoundingSphere(kugel, { offset: new C.HeadingPitchRange(0, C.Math.toRadians(-50), Math.max(1500, kugel.radius * 2.6)), duration: 2 });
  c3.ziel = { ...c3.ziel, lat: C.Math.toDegrees(C.Cartographic.fromCartesian(kugel.center).latitude), lon: C.Math.toDegrees(C.Cartographic.fromCartesian(kugel.center).longitude), h: 0, range: Math.max(1500, kugel.radius * 2.6), neigung: 50 };
  viewer.scene.requestRender();
}
const KM_MODUS = { auto: ["driving", "d", "mit dem Auto"], zu_fuss: ["walking", "w", "zu Fuß"], rad: ["bicycling", "b", "mit dem Rad"] };
function kmDauer(min) { const h = Math.floor(min / 60), m = min % 60; return h ? `${h} h ${m ? m + " min" : ""}`.trim() : `${m} min`; }

async function showKarte(card) {
  c3Weg();
  const d = card.daten || {};
  const route = d.von && d.nach ? { von: String(d.von), nach: String(d.nach), modus: d.modus || "auto" } : null;
  const ort = String(card.place || card.title || (route && route.nach) || "").trim();
  if (!ort) return;
  const tx = `${card.text || ""} ${card.title || ""}`;
  const modus0 = route ? "route" : /\b3d\b|drei ?d/i.test(tx) ? "3d" : /street|strasse|straße|unten|haus|gebäude|gebaeude/i.test(tx) ? "streetview" : /sat|oben|luft/i.test(tx) ? "satellit" : "karte";
  const gen = openStage("karte", route ? `WEG // ${route.von.toUpperCase()} → ${route.nach.toUpperCase()}` : `KARTE // ${ort.toUpperCase()}`);
  const bar = document.createElement("div"); bar.className = "km-bar";
  const box = document.createElement("div"); box.className = "km-box";
  const frame = document.createElement("iframe");
  frame.className = "km-frame"; frame.loading = "eager"; frame.referrerPolicy = "no-referrer-when-downgrade";
  frame.allow = "fullscreen"; frame.setAttribute("allowfullscreen", "");
  const drei = document.createElement("div"); drei.className = "km-3d"; drei.hidden = true;
  const info = document.createElement("div"); info.className = "km-info"; info.hidden = true;
  box.append(frame, drei, info);
  stageBody.append(bar, box);
  const key = await kmSchluessel();
  let geo = null;
  try { geo = await invoke("ort_finden", { name: ort }); } catch {}
  if (gen !== stageGen) return;
  const land = geo && geo.name && geo.land && geo.name === geo.land;
  const L = { ort, geo, route, modus: modus0, z: Number(card.zoom) || (land ? 5 : /wo liegt|wo ist/i.test(tx) ? 6 : geo && geo.genau ? 17 : 14), heading: 0, routeInfo: null };
  const wo = () => encodeURIComponent(geo ? `${geo.lat},${geo.lon}` : ort);
  const k = encodeURIComponent(key || "");
  const url = (m) => {
    if (m === "route" && route) {
      const [g, f] = KM_MODUS[route.modus] || KM_MODUS.auto;
      return key ? `https://www.google.com/maps/embed/v1/directions?key=${k}&origin=${encodeURIComponent(route.von)}&destination=${encodeURIComponent(route.nach)}&mode=${g}&language=de`
        : `https://maps.google.com/maps?saddr=${encodeURIComponent(route.von)}&daddr=${encodeURIComponent(route.nach)}&dirflg=${f}&hl=de&output=embed`;
    }
    if (m === "streetview") {
      if (!geo) return "";
      return key ? `https://www.google.com/maps/embed/v1/streetview?key=${k}&location=${geo.lat},${geo.lon}&heading=${L.heading}&pitch=5&fov=90&language=de`
        : `https://www.google.com/maps?layer=c&cbll=${geo.lat},${geo.lon}&cbp=11,${L.heading},0,0,0&output=svembed`;
    }
    if (m === "satellit") return key ? `https://www.google.com/maps/embed/v1/view?key=${k}&center=${geo ? `${geo.lat},${geo.lon}` : "46.5,11.35"}&zoom=${Math.min(21, L.z + 3)}&maptype=satellite`
      : `https://www.google.com/maps?q=${wo()}&t=k&z=${Math.min(20, L.z + 3)}&output=embed`;
    return key ? `https://www.google.com/maps/embed/v1/place?key=${k}&q=${encodeURIComponent(geo && geo.genau ? `${geo.lat},${geo.lon}` : ort)}&zoom=${L.z}&language=de`
      : `https://www.google.com/maps?q=${wo()}&z=${L.z}&hl=de&output=embed`;
  };
  // Echtes 3D in Nova (CesiumJS): Kamera schaut schräg auf das Gebäude/den Ort; beim Weg liegt die Strecke als Linie drauf
  const zeige3d = async () => {
    frame.hidden = true; drei.hidden = false;
    if (!geo && !(route && L.routeInfo)) { drei.innerHTML = `<div class="km-hinweis">Den Ort habe ich nicht gefunden.</div>`; return; }
    try {
      if (!L.c3) {
        drei.innerHTML = `<div class="km-hinweis">3D-Globus lädt …</div>`;
        const box3 = document.createElement("div"); box3.className = "km-c3";
        const c3 = await c3Bauen(box3, key);
        if (gen !== stageGen) { c3.viewer.destroy(); return; }
        drei.innerHTML = ""; drei.append(box3);
        c3.viewer.resize();
        L.c3 = c3;
        if (!c3.google) {
          const h = document.createElement("div"); h.className = "km-c3-hinweis";
          h.textContent = key ? "Google-3D nicht erreichbar (Map Tiles API aktiv?) – Satellitenbild" : "Satellit · für 3D-Gebäude: Google-Maps-Schlüssel in den Einstellungen";
          drei.append(h);
        }
      }
      const c3 = L.c3;
      if (route && L.routeInfo) { c3.ziel = c3.ziel || { lat: 0, lon: 0, range: 3000 }; c3Weg_zeichnen(c3, L.routeInfo); return; }
      const hoehe = await c3Hoehe(c3, geo.lat, geo.lon);
      c3.ziel = { lat: geo.lat, lon: geo.lon, h: hoehe, heading: L.heading, range: geo.genau ? 420 : land ? 1500000 : c3.google ? 4500 : 9000, neigung: geo.genau ? 30 : land ? 80 : 40 };
      c3Fliegen(c3);
    } catch (e) {
      drei.innerHTML = `<div class="km-hinweis">Der 3D-Globus lädt nicht: ${esc(String(e && e.message || e).slice(0, 140))}</div>`;
    }
  };
  const knoepfe = {};
  const zeigen = (m) => {
    if (m === "streetview" && !geo) m = "karte";
    if (m === "route" && !route) m = "karte";
    L.modus = m;
    for (const kk in knoepfe) knoepfe[kk].classList.toggle("on", kk === m);
    info.hidden = !((m === "route" || (m === "3d" && route)) && L.routeInfo);
    if (m === "3d") { zeige3d(); return; }
    drei.hidden = true; frame.hidden = false;
    frame.src = url(m);
  };
  const modi = [["karte", "Karte"], ["satellit", "Satellit"], ["streetview", "Street View"], ["3d", "3D"]];
  if (route) modi.unshift(["route", "Weg"]);
  for (const [kk, label] of modi) {
    const b = document.createElement("button"); b.type = "button"; b.textContent = label;
    if (kk === "streetview" && !geo) b.disabled = true;
    b.onclick = () => zeigen(kk);
    knoepfe[kk] = b; bar.append(b);
  }
  for (const [lab, fn] of [["−", () => kmZoom(-2)], ["+", () => kmZoom(2)], ["⟲", () => kmDreh(-90)], ["⟳", () => kmDreh(90)]]) {
    const b = document.createElement("button"); b.type = "button"; b.className = "km-mini"; b.textContent = lab; b.onclick = fn; bar.append(b);
  }
  if (geo && !route) { const s2 = document.createElement("span"); s2.className = "km-ort"; s2.textContent = `${geo.name}${geo.land && geo.land !== geo.name ? ", " + geo.land : ""}`; bar.append(s2); }
  L.zeigen = zeigen; L.gen = gen;
  kmLage = L;
  zeigen(modus0);
  // Weg: Dauer + Strecke (OpenStreetMap) groß einblenden
  if (route) {
    try {
      const r = await invoke("route", { von: route.von, nach: route.nach, modus: route.modus });
      if (gen !== stageGen) return;
      L.routeInfo = r;
      const wie = (KM_MODUS[r.modus] || KM_MODUS.auto)[2];
      info.innerHTML = `<div class="km-dauer">${kmDauer(r.minuten)}</div><div class="km-strecke">${r.km.toLocaleString("de-DE")} km · ${wie}</div><div class="km-von">${esc(r.von)} → ${esc(r.nach)}</div><small>ohne Verkehr</small>`;
      info.hidden = L.modus !== "route";
      if (L.modus === "3d") zeige3d();
      const s3 = document.createElement("span"); s3.className = "km-ort"; s3.textContent = `${kmDauer(r.minuten)} · ${r.km.toLocaleString("de-DE")} km`; bar.append(s3);
    } catch (e) { toast(`Weg: ${e}`, 6000); }
  }
}
const kmOffen = () => kmLage && stageIsOpen() && stageKind === "karte" && kmLage.gen === stageGen;
// Rein/raus: Karte und Satellit über die Zoomstufe; in Street View heißt „rein“ eher „hin“ → bleibt, wo es ist
function kmZoom(d) {
  if (!kmOffen()) return false;
  if (kmLage.modus === "3d" && kmLage.c3 && kmLage.c3.ziel) { const z = kmLage.c3.ziel; z.range = Math.max(60, Math.min(2e7, z.range * (d > 0 ? 0.45 : 2.2))); c3Fliegen(kmLage.c3, 0.9); return true; }
  if (kmLage.modus === "streetview") kmLage.modus = "satellit";
  kmLage.z = Math.max(2, Math.min(19, kmLage.z + d));
  kmLage.zeigen(kmLage.modus);
  return true;
}
// Drehen: in Street View dreht sich der Blick; auf der Karte geht Drehen in der Google-Einbettung nicht → Street View
function kmDreh(grad) {
  if (!kmOffen()) return false;
  if (kmLage.modus === "3d" && kmLage.c3 && kmLage.c3.ziel) { kmLage.heading = ((kmLage.heading + grad) % 360 + 360) % 360; kmLage.c3.ziel.heading = kmLage.heading; c3Fliegen(kmLage.c3, 1.2); return true; }
  if (kmLage.modus !== "streetview") { if (!kmLage.geo) return false; kmLage.modus = "streetview"; }
  kmLage.heading = ((kmLage.heading + grad) % 360 + 360) % 360;
  kmLage.zeigen("streetview");
  return true;
}
function kmModus(m) { if (!kmOffen()) return false; kmLage.zeigen(m); return true; }
