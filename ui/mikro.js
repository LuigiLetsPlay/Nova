"use strict";
// ---------------------------------------------------------------------------
// Mikrofon: welches Gerät Nova nimmt, ob wirklich Ton ankommt, und ein Hör-Test, der Schicht für Schicht zeigt,
// wo es hängt (Gerät → Ton → Sprache → „Hey Nova“ → Live-Gespräch). Alles lokal.
// ---------------------------------------------------------------------------
const MIKRO_MERK = "nova-mikro"; // gewähltes Gerät (leer = das Standard-Mikrofon von Windows)
const mikro = { geraete: [], test: null };
window.mikro = mikro;

function mikroGewaehlt() { try { return localStorage.getItem(MIKRO_MERK) || ""; } catch { return ""; } }

// Einstellungen für getUserMedia: sein gewähltes Mikrofon, sonst das Windows-Standardgerät
function mikroAudio(basis) {
  const a = Object.assign({}, basis || {});
  const id = mikroGewaehlt();
  if (id) a.deviceId = { exact: id };
  return a;
}
window.mikroAudio = mikroAudio;

// Holt das Mikrofon. Ist das gewählte Gerät nicht mehr da, nimmt Nova das Standardgerät und sagt es.
async function mikroHolen(basis) {
  try {
    return await navigator.mediaDevices.getUserMedia({ audio: mikroAudio(basis) });
  } catch (e) {
    const weg = e && (e.name === "OverconstrainedError" || e.name === "NotFoundError");
    if (!mikroGewaehlt() || !weg) throw e;
    try { localStorage.removeItem(MIKRO_MERK); } catch {}
    try { invoke("log_ereignis", { text: "Mikrofon: das gewählte Gerät ist nicht mehr da – nehme das Standard-Mikrofon von Windows" }).catch(() => {}); } catch {}
    return await navigator.mediaDevices.getUserMedia({ audio: Object.assign({}, basis || {}) });
  }
}
window.mikroHolen = mikroHolen;

// Alle Mikrofone (ohne die Doppel-Einträge „Standard“ und „Kommunikation“)
async function mikroGeraete() {
  let alle = [];
  try { alle = await navigator.mediaDevices.enumerateDevices(); } catch {}
  const ein = alle.filter((d) => d.kind === "audioinput");
  const std = ein.find((d) => d.deviceId === "default");
  mikro.standard = std ? std.label.replace(/^(Standard|Default)\s*[-–]\s*/i, "") : "";
  mikro.geraete = ein.filter((d) => d.deviceId && d.deviceId !== "default" && d.deviceId !== "communications")
    .map((d, i) => ({ id: d.deviceId, name: d.label || `Mikrofon ${i + 1}` }));
  return mikro.geraete;
}

// Anderes Mikrofon wählen: alle drei Stellen (Ohr, Live-Gespräch, Aufnahme) nehmen es sofort
function mikroSetzen(id, warum) {
  try { if (id) localStorage.setItem(MIKRO_MERK, id); else localStorage.removeItem(MIKRO_MERK); } catch {}
  const g = mikro.geraete.find((x) => x.id === id);
  try { invoke("log_ereignis", { text: `Mikrofon gewählt: ${g ? g.name : "Standard von Windows"}${warum ? ` (${warum})` : ""}` }).catch(() => {}); } catch {}
  try { if (typeof releaseMic === "function") releaseMic(); } catch {}
  try { window.ohrMikroNeu && window.ohrMikroNeu(); } catch {}
  try { window.liveMikroNeu && window.liveMikroNeu(); } catch {}
}
window.mikroSetzen = mikroSetzen;

// Wie laut ist ein Tonstück? (0 = digitale Stille, ~0.02 = leises Sprechen, ~0.1 = normales Sprechen)
function mikroLaut(f) { let q = 0; for (let i = 0; i < f.length; i++) q += f[i] * f[i]; return Math.sqrt(q / Math.max(1, f.length)); }
window.mikroLaut = mikroLaut;

// In Worten, was ein Pegel bedeutet
function mikroPegelWort(p) {
  if (!(p > 0.00002)) return "kein Ton";
  if (p < 0.004) return "fast nichts";
  if (p < 0.015) return "sehr leise";
  if (p < 0.25) return "gut";
  return "sehr laut";
}
window.mikroPegelWort = mikroPegelWort;

// Hört einige Sekunden auf ALLEN Mikrofonen gleichzeitig und misst, wo seine Stimme wirklich ankommt
async function mikroAlleMessen(ms) {
  const ger = await mikroGeraete();
  const ac = new AudioContext();
  const lauf = [];
  for (const g of ger) {
    const e = { id: g.id, name: g.name, spitze: 0, fehler: "" };
    try {
      const s = await navigator.mediaDevices.getUserMedia({ audio: { deviceId: { exact: g.id }, echoCancellation: false, noiseSuppression: false, autoGainControl: false } });
      const an = ac.createAnalyser(); an.fftSize = 2048;
      ac.createMediaStreamSource(s).connect(an);
      e.s = s; e.an = an; e.buf = new Float32Array(an.fftSize);
    } catch (err) { e.fehler = (err && err.name) || "Fehler"; }
    lauf.push(e);
  }
  const ende = Date.now() + ms;
  while (Date.now() < ende) {
    for (const e of lauf) if (e.an) { e.an.getFloatTimeDomainData(e.buf); e.spitze = Math.max(e.spitze, mikroLaut(e.buf)); }
    await new Promise((r) => setTimeout(r, 50));
  }
  for (const e of lauf) { try { e.s && e.s.getTracks().forEach((t) => t.stop()); } catch {} }
  try { ac.close(); } catch {}
  return lauf.map((e) => ({ id: e.id, name: e.name, spitze: e.spitze, fehler: e.fehler }));
}

// Das Urteil in einem Satz: die erste Schicht, an der es hängt
function mikroUrteil(t) {
  if (t.freigabe === "denied" || t.geraeteFehler) return "Nova darf nicht ans Mikrofon. Prüf in Windows: Einstellungen → Datenschutz und Sicherheit → Mikrofon → „Desktop-Apps den Zugriff auf Ihr Mikrofon erlauben“.";
  if (!t.geraete.length) return "Windows meldet Nova kein einziges Mikrofon. Ist es eingesteckt und in Windows unter System → Sound → Eingabe zu sehen?";
  if (t.ohrFehler) return `Novas Ohr läuft nicht: ${t.ohrFehler}`;
  if (!t.ohrBereit) return "Novas Ohr lädt noch. Warte ein paar Sekunden und mach den Test nochmal.";
  if (t.gewechselt) return `Auf „${t.vorher}“ kam kein Ton an, auf „${t.geraet}“ schon. Ich habe umgestellt. Sag jetzt nochmal „Hey Nova“.`;
  if (!(t.spitze > 0.004)) return `Vom Mikrofon „${t.geraet || "?"}“ kommt kein Ton bei Nova an${t.beste && t.beste.spitze > 0.004 ? "" : ", auch von keinem anderen"}. Ist es stumm geschaltet (Taste am Mikrofon, Headset, Windows-Lautstärke)?`;
  if (!(t.vad > 0.5)) return "Ich höre Ton, erkenne aber keine Sprache. Sprich bitte näher am Mikrofon oder stell es in Windows lauter.";
  if (t.ort === "handy") return "Ich höre dich. Nova ist aber gerade auf deinem Handy, darum bleibt der PC still. Sag am Handy „Nova switch PC“ oder klick auf das Tray-Symbol.";
  if (!t.geweckt) return "Ich höre dich, aber „Nova“ habe ich nicht erkannt. Drück „Weckwort lernen“ und sag fünfmal „Nova“.";
  if (!t.schluessel && t.zuhoeren !== "immer") return "Ich höre dich und erkenne „Hey Nova“. Aber Zuhören steht auf „Leertaste / Klick“ und der Google-Schlüssel fürs Live-Reden fehlt. Stell hier „Immer auf das Weckwort“ ein oder trag den Schlüssel unter Freie KIs ein.";
  if (!t.schluessel) return "Ich höre dich und erkenne „Hey Nova“. Für das schnelle Live-Reden fehlt der Google-Schlüssel (Einstellungen → Freie KIs → Erweitert).";
  if (!t.liveVerbunden) return `Ich höre dich und erkenne „Hey Nova“. Aber das Live-Gespräch mit Google ist nicht verbunden${t.liveFehler ? `: ${t.liveFehler}` : "."}`;
  return "Alles gut: Ich höre dich und erkenne „Hey Nova“.";
}
window.mikroUrteil = mikroUrteil;

// Der Bericht als Text (zum Kopieren). Enthält keine Schlüssel.
function mikroBericht(t) {
  const z = [];
  z.push(`Nova Hör-Bericht · ${new Date().toLocaleString("de-DE")}`);
  z.push(`Urteil: ${mikroUrteil(t)}`);
  z.push(`Mikrofon in Benutzung: ${t.geraet || "keins"}${t.stumm ? " (STUMM gemeldet)" : ""} · gewählt: ${t.wahl || "Standard von Windows"}${t.standard ? ` · Windows-Standard: ${t.standard}` : ""}`);
  z.push(`Freigabe: ${t.freigabe || "unbekannt"}`);
  z.push("Alle Mikrofone (lautester Moment im Test):");
  for (const g of t.alle) z.push(`  - ${g.name}: ${g.fehler ? `nicht lesbar (${g.fehler})` : `${g.spitze.toFixed(4)} (${mikroPegelWort(g.spitze)})`}`);
  if (!t.alle.length) z.push("  (keins)");
  z.push(`Ohr: ${t.ohrBereit ? "läuft" : "läuft NICHT"}${t.ohrFehler ? ` – ${t.ohrFehler}` : ""} · Ton im Ohr: ${t.spitze.toFixed(4)} (${mikroPegelWort(t.spitze)}) · Sprache erkannt: ${t.vad.toFixed(2)}`);
  z.push(`Weckwort: höchster Wert ${t.wert.toFixed(2)} · erkannt: ${t.geweckt ? "ja" : "nein"} · eigene Beispiele: ${t.vorlagen}`);
  z.push(`Zuhören: ${t.zuhoeren} · Weckwort-Einstellung: ${t.weckwort} · Nur meine Stimme: ${t.stimmsperre ? "an" : "aus"} · Nova ist: ${t.ort}`);
  z.push(`Live: ${t.liveAn ? (t.liveVerbunden ? `verbunden (${t.liveModell}${t.liveHaende ? ", mit Händen" : ", ohne Hände"})` : "an, aber NICHT verbunden") : "aus"} · Google-Schlüssel: ${t.schluessel ? "da" : "FEHLT"}${t.liveFehler ? ` · letzte Fehler: ${t.liveFehler}` : ""}`);
  z.push(`Tonverarbeitung: ${t.ctx || "?"} · Zustand: ${t.zustand}`);
  return z.join("\n");
}
window.mikroBericht = mikroBericht;

// Der Hör-Test: Er spricht ein paar Sekunden, Nova misst alles gleichzeitig
async function mikroTest(ms, melde) {
  const sag = melde || (() => {});
  const t = { alle: [], geraete: [], spitze: 0, vad: 0, wert: 0, geweckt: false };
  try { const p = await navigator.permissions.query({ name: "microphone" }); t.freigabe = p.state; } catch { t.freigabe = ""; }
  // Erst einmal kurz das Mikrofon holen: ohne Freigabe nennt Windows keine Gerätenamen
  try { const s = await navigator.mediaDevices.getUserMedia({ audio: true }); s.getTracks().forEach((x) => x.stop()); }
  catch (e) { t.geraeteFehler = (e && e.name) || "Fehler"; }
  t.geraete = await mikroGeraete();
  const o = window.ohr || {};
  const wach = (e) => { t.geweckt = true; t.wert = Math.max(t.wert, (e.detail && e.detail.wert) || 0); };
  window.addEventListener("nova-weckwort", wach);
  o.testSpitze = 0;
  const takt = setInterval(() => { t.vad = Math.max(t.vad, o.vad || 0); t.wert = Math.max(t.wert, o.wert || 0); sag(Math.min(1, (o.pegel || 0) * 8)); }, 60);
  t.alle = await mikroAlleMessen(ms);
  clearInterval(takt);
  window.removeEventListener("nova-weckwort", wach);
  t.spitze = o.testSpitze || 0;
  t.ohrBereit = !!o.bereit; t.ohrFehler = o.fehler || ""; t.vorlagen = (o.vorlagen || []).length;
  t.geraet = o.geraet || ""; t.stumm = !!o.stumm; t.ctx = o.ctx ? o.ctx.state : "";
  t.standard = mikro.standard || "";
  const wahl = mikroGewaehlt(); const gw = t.geraete.find((g) => g.id === wahl);
  t.wahl = gw ? gw.name : "";
  t.beste = t.alle.slice().sort((a, b) => b.spitze - a.spitze)[0] || null;
  const s = (typeof settings !== "undefined" && settings) || {};
  t.zuhoeren = s.listen_mode === "immer" ? "immer" : "Leertaste / Klick"; t.weckwort = s.wake_word || ""; t.stimmsperre = !!s.voice_lock;
  t.ort = typeof novaWhere !== "undefined" ? novaWhere : "pc"; t.zustand = typeof state !== "undefined" ? state : "";
  try { const z = await invoke("echtzeit_zugang"); t.schluessel = !!(z && z.key); } catch { t.schluessel = false; }
  const l = typeof live !== "undefined" ? live : {};
  t.liveAn = !!l.an; t.liveVerbunden = !!l.verbunden; t.liveModell = l.modell || ""; t.liveHaende = !!l.haende;
  t.liveFehler = (l.fehler || []).slice(-3).join(" | ");
  // Das benutzte Mikrofon ist still, ein anderes hört ihn deutlich → umstellen
  const jetzt = t.alle.find((g) => g.name === t.geraet) || t.alle.find((g) => g.id === wahl);
  const jetztLaut = Math.max(t.spitze, jetzt ? jetzt.spitze : 0);
  if (t.beste && t.beste.spitze > 0.02 && jetztLaut < t.beste.spitze * 0.15 && t.beste.name !== t.geraet) {
    t.gewechselt = true; t.vorher = t.geraet || "Standard"; t.geraet = t.beste.name;
    mikroSetzen(t.beste.id, "im Hör-Test als einziges mit Ton erkannt");
  }
  mikro.test = t;
  try { invoke("log_ereignis", { text: `Hör-Test: ${mikroUrteil(t)}` }).catch(() => {}); } catch {}
  return t;
}
window.mikroTest = mikroTest;

// --- Bedienung in den Einstellungen (Stimme & Zuhören) ---
async function mikroListeZeigen() {
  const wahl = document.getElementById("mikro-wahl");
  if (!wahl) return;
  const ger = await mikroGeraete();
  const id = mikroGewaehlt();
  wahl.innerHTML = "";
  const std = document.createElement("option");
  std.value = ""; std.textContent = `Standard von Windows${mikro.standard ? ` (${mikro.standard})` : ""}`;
  wahl.append(std);
  for (const g of ger) { const o = document.createElement("option"); o.value = g.id; o.textContent = g.name; wahl.append(o); }
  wahl.value = ger.some((g) => g.id === id) ? id : "";
}
window.addEventListener("DOMContentLoaded", () => {
  const wahl = document.getElementById("mikro-wahl"), knopf = document.getElementById("btn-mikro-test");
  const balken = document.getElementById("mikro-balken"), stand = document.getElementById("mikro-stand");
  const bericht = document.getElementById("hoer-bericht"), kopie = document.getElementById("btn-bericht-kopieren");
  if (wahl) {
    wahl.addEventListener("change", () => { mikroSetzen(wahl.value, "von Hand gewählt"); });
    wahl.addEventListener("pointerdown", () => { mikroListeZeigen(); });
    mikroListeZeigen();
    try { navigator.mediaDevices.addEventListener("devicechange", mikroListeZeigen); } catch {}
  }
  // Pegel und Stand laufend zeigen
  setInterval(() => {
    const o = window.ohr || {};
    if (balken && !mikro.laeuft) balken.style.width = `${Math.round(Math.min(1, (o.pegel || 0) * 8) * 100)}%`;
    if (stand && !mikro.laeuft && !mikro.test) {
      stand.textContent = o.bereit
        ? `Nova hört auf: ${o.geraet || "Mikrofon"}${o.stumm ? " (stumm gemeldet!)" : ""}. Sprich: Der Balken muss ausschlagen.`
        : (o.fehler || "Mikrofon wird geholt …");
    }
  }, 120);
  if (knopf) knopf.addEventListener("click", async () => {
    if (mikro.laeuft) return;
    mikro.laeuft = true; mikro.test = null;
    knopf.disabled = true;
    if (bericht) bericht.hidden = true;
    if (kopie) kopie.hidden = true;
    if (stand) stand.textContent = "Sprich jetzt 6 Sekunden lang, zum Beispiel: „Hey Nova, hörst du mich?“";
    try {
      const t = await mikroTest(6000, (p) => { if (balken) balken.style.width = `${Math.round(p * 100)}%`; });
      if (stand) stand.textContent = mikroUrteil(t);
      if (bericht) { bericht.textContent = mikroBericht(t); bericht.hidden = false; }
      if (kopie) kopie.hidden = false;
      mikroListeZeigen();
    } catch (e) {
      if (stand) stand.textContent = `Der Hör-Test ging nicht: ${String((e && e.message) || e).slice(0, 160)}`;
    } finally { mikro.laeuft = false; knopf.disabled = false; }
  });
  if (kopie) kopie.addEventListener("click", async () => {
    const text = bericht ? bericht.textContent : "";
    try { await navigator.clipboard.writeText(text); if (typeof toast === "function") toast("Bericht kopiert. Füg ihn einfach in den Chat ein.", 5000); }
    catch { if (bericht) { const r = document.createRange(); r.selectNodeContents(bericht); const s = getSelection(); s.removeAllRanges(); s.addRange(r); } if (typeof toast === "function") toast("Bericht ist markiert: mit Strg+C kopieren.", 6000); }
  });
});
