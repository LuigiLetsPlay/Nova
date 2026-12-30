// Nova auf der Meta Ray-Ban Display.
// Die Brille wirft Fragen verschlüsselt in einen geheimen Briefkasten bei ntfy.sh, Nova am PC holt sie dort ab
// und antwortet in einen zweiten. Der Schlüssel steht nur hinter # im Link (geht nie an einen Server).
import { schluessel, seal, open } from "./krypto.js";

const $ = (id) => document.getElementById(id);
const augen = $("augen"), status = $("status"), frageEl = $("frage"), antwortEl = $("antwort"), seiteEl = $("seite");
const eingabe = $("eingabe"), form = $("form");

const params = new URLSearchParams(location.hash.slice(1));
let token = params.get("k") || "";
try {
  if (token) localStorage.setItem("nova-k", token);
  else token = localStorage.getItem("nova-k") || "";
} catch {}
const base = (params.get("n") || "https://ntfy.sh").replace(/\/$/, "");
let vorlesen = true;
try { vorlesen = localStorage.getItem("nova-vorlesen") !== "0"; } catch {}

let k = null;
let pcDa = false;
const offen = new Map(); // id → {angekommen, fertig, timer}

function zustand(art, text) {
  augen.className = art;
  if (text !== undefined) status.textContent = text;
}

function zeigeAntwort(text) {
  antwortEl.textContent = text;
  antwortEl.scrollTop = 0;
  seitenAnzeige();
}

function seitenAnzeige() {
  const h = antwortEl.clientHeight || 1;
  const n = Math.max(1, Math.ceil(antwortEl.scrollHeight / h - 0.05));
  const i = Math.min(n, Math.floor(antwortEl.scrollTop / h + 0.05) + 1);
  seiteEl.textContent = n > 1 ? `Seite ${i}/${n} ▼` : "";
}

function blaettern(richtung) {
  const schritt = antwortEl.clientHeight - 40;
  antwortEl.scrollTop = Math.max(0, antwortEl.scrollTop + richtung * schritt);
  seitenAnzeige();
}

function sprich(text) {
  if (!vorlesen || !("speechSynthesis" in window) || !text) return;
  try {
    speechSynthesis.cancel();
    const u = new SpeechSynthesisUtterance(text);
    u.lang = "de-DE";
    const de = speechSynthesis.getVoices().find((v) => /^de/i.test(v.lang));
    if (de) u.voice = de;
    u.onstart = () => augen.classList.contains("ruhig") && zustand("spricht");
    u.onend = () => augen.classList.contains("spricht") && zustand("ruhig");
    speechSynthesis.speak(u);
  } catch {}
}

async function senden(nachricht) {
  const id = (crypto.randomUUID?.() || String(Math.random()).slice(2)).replace(/-/g, "").slice(0, 20);
  const body = JSON.stringify({ id, zeit: Math.floor(Date.now() / 1000), ...nachricht });
  const r = await fetch(`${base}/${k.frageTopic}`, { method: "POST", body: await seal(k.key, body) });
  if (!r.ok) throw new Error(`Briefkasten ${r.status}`);
  return id;
}

/** Fragt Nova und wartet auf die Antwort (für Eingabe und Meta-AI-Werkzeug). */
function frage(text) {
  return new Promise(async (resolve) => {
    let id;
    try {
      id = await senden({ art: "frage", text });
    } catch (e) {
      return resolve({ fehler: "Keine Internetverbindung zum Briefkasten." });
    }
    const eintrag = { resolve, timer: null };
    // Ohne „angekommen“ nach 12 s läuft Nova am PC vermutlich nicht
    eintrag.timer = setTimeout(() => {
      offen.delete(id);
      pcDa = false;
      resolve({ fehler: "Nova am PC antwortet nicht. Läuft Nova und hat der PC Internet?" });
    }, 12000);
    offen.set(id, eintrag);
  });
}

async function fragen(text) {
  text = (text || "").trim();
  if (!text) return;
  frageEl.textContent = text;
  zeigeAntwort("");
  zustand("denkt", "Nova denkt …");
  try { speechSynthesis.cancel(); } catch {}
  const r = await frage(text);
  if (r.fehler) {
    zustand("fehler", "Fehler");
    zeigeAntwort(r.fehler);
    return r.fehler;
  }
  zustand("ruhig", "Nova");
  zeigeAntwort(r.antwort);
  sprich(r.antwort);
  return r.antwort;
}

async function nachricht(rohtext) {
  const klar = await open(k.key, rohtext);
  if (!klar) return;
  let m;
  try { m = JSON.parse(klar); } catch { return; }
  if (m.typ === "da") {
    pcDa = true;
    const e = offen.get(m.id);
    if (e) { clearTimeout(e.timer); offen.delete(m.id); e.resolve({ antwort: "" }); }
    if (!offen.size) zustand("ruhig", "Nova ist da" + (m.pc ? ` (${m.pc})` : "") + " · tippen zum Fragen");
    return;
  }
  const e = offen.get(m.id);
  if (!e) return;
  if (m.typ === "angekommen") {
    pcDa = true;
    clearTimeout(e.timer);
    e.timer = setTimeout(() => { offen.delete(m.id); e.resolve({ fehler: "Nova braucht zu lange. Schau am PC nach." }); }, 240000);
    return;
  }
  clearTimeout(e.timer);
  offen.delete(m.id);
  e.resolve(m.typ === "fehler" ? { fehler: m.fehler || "Fehler am PC" } : { antwort: m.antwort || "(keine Antwort)" });
}

function abonnieren() {
  const es = new EventSource(`${base}/${k.antwortTopic}/sse`);
  es.onmessage = async (ev) => {
    let msg;
    try { msg = JSON.parse(ev.data); } catch { return; }
    if (msg.event !== "message") return;
    let text = msg.message;
    // Große Nachrichten legt ntfy als Anhang ab
    if (msg.attachment?.url?.startsWith(base)) {
      try { text = await (await fetch(msg.attachment.url)).text(); } catch { return; }
    }
    if (text) nachricht(text);
  };
  es.onerror = () => { if (!offen.size) zustand("weg", "Verbindung weg, verbinde neu …"); };
  es.onopen = () => hallo();
  return es;
}

async function hallo() {
  if (offen.size) return;
  zustand("ruhig", "suche Nova am PC …");
  const id = await senden({ art: "hallo" }).catch(() => null);
  if (!id) return zustand("weg", "Kein Internet");
  const e = { resolve: () => {}, timer: null };
  e.timer = setTimeout(() => {
    offen.delete(id);
    pcDa = false;
    zustand("weg", "Nova am PC ist aus");
  }, 10000);
  offen.set(id, e);
}

// Steuerung: Neural Band / Bügel-Touchpad schicken Pfeiltasten und Enter
document.addEventListener("keydown", (ev) => {
  if (document.activeElement === eingabe) return;
  if (ev.key === "Enter") { ev.preventDefault(); eingabe.focus(); }
  else if (ev.key === "ArrowDown") { ev.preventDefault(); blaettern(1); }
  else if (ev.key === "ArrowUp") { ev.preventDefault(); blaettern(-1); }
  else if (ev.key === "ArrowRight" || ev.key === "ArrowLeft") {
    vorlesen = !vorlesen;
    try { localStorage.setItem("nova-vorlesen", vorlesen ? "1" : "0"); } catch {}
    if (!vorlesen) try { speechSynthesis.cancel(); } catch {}
    status.textContent = vorlesen ? "Vorlesen an" : "Vorlesen aus";
  }
});
document.getElementById("app").addEventListener("click", (ev) => { if (ev.target !== eingabe) eingabe.focus(); });

function abschicken() {
  const t = eingabe.value;
  eingabe.value = "";
  eingabe.blur();
  fragen(t);
}
form.addEventListener("submit", (ev) => { ev.preventDefault(); abschicken(); });
eingabe.addEventListener("change", () => eingabe.value.trim() && abschicken());

// Meta AI darf Nova fragen, solange diese App vorne ist („Hey Meta, frag Nova …“)
function werkzeugAnmelden() {
  const mc = document.modelContext || navigator.modelContext;
  if (!mc?.registerTool) return;
  try {
    mc.registerTool({
      name: "nova_fragen",
      description: "Frag Nova, den persönlichen Assistenten auf dem PC des Nutzers. Nova kann den PC bedienen, kennt seinen Kalender, seine Notizen und Erinnerungen. Gib die Bitte wörtlich auf Deutsch weiter.",
      inputSchema: { type: "object", properties: { frage: { type: "string", description: "Was Nova tun oder beantworten soll" } }, required: ["frage"] },
      async execute(args) {
        const text = await fragen(String(args?.frage || ""));
        return { content: [{ type: "text", text: text || "" }] };
      },
    });
  } catch {}
}

(async () => {
  if (!token || token.length < 32) {
    zustand("fehler", "Kein Schlüssel");
    zeigeAntwort("Öffne Nova am PC → Einstellungen → Brille → „Brillen-Link kopieren“ und trag den Link in der Meta-AI-App als Web-App ein.");
    return;
  }
  if (!crypto?.subtle) {
    zustand("fehler", "Verschlüsselung fehlt");
    zeigeAntwort("Diese Seite muss über https laufen.");
    return;
  }
  k = await schluessel(token);
  abonnieren();
  werkzeugAnmelden();
  antwortEl.addEventListener("scroll", seitenAnzeige);
  document.addEventListener("visibilitychange", () => document.visibilityState === "visible" && hallo());
  window.__nova = { fragen, zustand: () => ({ pcDa, status: status.textContent, antwort: antwortEl.textContent }) };
})();
