"use strict";

// ---------------------------------------------------------------------------
// Verbindung zum Rust-Kern
// ---------------------------------------------------------------------------
const tauri = window.__TAURI__;
const invoke = (cmd, args) => tauri.core.invoke(cmd, args);
const listen = (evt, cb) => tauri.event.listen(evt, cb);

const $ = (sel) => document.querySelector(sel);
const app = $("#app");
const inputEl = $("#input");
const micBtn = $("#btn-mic");
const statusEl = $("#status");

let settings = null;
let state = "idle"; // idle | listening | thinking | speaking
let warnedVoice = false;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const cap = (s) => (s ? s[0].toUpperCase() + s.slice(1) : s);

// ---------------------------------------------------------------------------
// Novas Gesicht: zwei Augen + Strahlenkranz, der auf Stimme und Mikro reagiert
// ---------------------------------------------------------------------------
const canvas = $("#eyes");
const ctx = canvas.getContext("2d");
let level = 0;                    // 0..1 Lautstärke (Mikro oder Novas Stimme)
let lvl = 0;                      // geglättet
let spectrum = null;              // Frequenzdaten (Uint8Array) während Sprechen/Zuhören
// Schallwelle: ein glatter Ring um die Augen, der sich nur bewegt, wenn wirklich jemand spricht
const BANDS = 6;
const bandLv = new Float32Array(BANDS);
const BAND_PHASE = [0.3, 1.9, 4.1, 2.7, 5.2, 0.9];
let waveGlow = 0;                 // 0 = unsichtbar, 1 = voll leuchtend
let hearing = false;              // er spricht gerade (auch beim Dauerzuhören, wenn der Zustand noch „idle“ ist)
let thinkF = 0;                   // 0..1 wie nachdenklich Nova gerade schaut
let waveT = 0, lastT = 0;         // Zeit für den Ring (läuft beim Nachdenken in Zeitlupe)
let thinkSide = 1;                // wohin er beim Nachdenken schaut

const gaze = { x: 0, y: 0, tx: 0, ty: 0, until: 0 };
let blinkQueue = [];              // geplante Blinzel-Zeitpunkte
let nextIdle = performance.now() + 3000;
let mood = { squint: 0, target: 0, until: 0 };   // 0 = normal, >0 = freundlich zusammengekniffen
const look = { open: 1, color: [127, 232, 255] };

const STATE_LOOK = {
  idle:      { open: 1.0,  color: [127, 232, 255] },
  listening: { open: 1.1,  color: [120, 255, 205] },
  thinking:  { open: 0.8,  color: [170, 160, 255] },
  speaking:  { open: 1.0,  color: [150, 238, 255] },
};

function resizeCanvas() {
  const r = canvas.getBoundingClientRect();
  const dpr = window.devicePixelRatio || 1;
  canvas.width = Math.max(1, r.width * dpr);
  canvas.height = Math.max(1, r.height * dpr);
}
new ResizeObserver(resizeCanvas).observe(canvas);

/** Kurz irgendwohin schauen (x/y von -1 bis 1), danach wieder zu dir. */
function lookAt(x, y, holdMs = 1400) {
  gaze.tx = x;
  gaze.ty = y;
  gaze.until = performance.now() + holdMs;
}
function lookAtUser() { gaze.tx = 0; gaze.ty = 0; gaze.until = 0; }
function blink(times = 1) {
  const t = performance.now();
  for (let i = 0; i < times; i++) blinkQueue.push(t + i * 230);
}
const boardOpen = () => document.querySelectorAll("#cards .card").length > 0;

function idleBehaviour(t) {
  if (t < nextIdle) return;
  nextIdle = t + 2500 + Math.random() * 4500;
  if (state === "thinking") {
    // nachdenklich zur Seite schauen, nur ganz langsam ein wenig wandern
    if (Math.random() < 0.2) thinkSide = -thinkSide;
    lookAt(thinkSide * (0.6 + Math.random() * 0.2), -0.3 - Math.random() * 0.25, 6000);
    nextIdle = t + 4000 + Math.random() * 3000;
    return;
  }
  if (state !== "idle") return;
  const r = Math.random();
  if (r < 0.35) lookAt((Math.random() - 0.5) * 1.2, (Math.random() - 0.5) * 0.6, 900 + Math.random() * 1400);
  else if (r < 0.55) blink(2);
  else if (r < 0.7 && boardOpen()) {
    const cards = document.querySelectorAll("#cards .card");
    glanceAt(cards[Math.floor(Math.random() * cards.length)], 1300);
  }
  else if (r < 0.8) { mood.target = 0.35; mood.until = t + 1400; }  // kurzes „Lächeln“
  else blink(1);
}

function drawEyes(t) {
  const w = canvas.width, h = canvas.height;
  ctx.clearRect(0, 0, w, h);
  const U = Math.min(w, h) / 100;
  const cxBase = w / 2, cyBase = h / 2;
  const target = STATE_LOOK[state] || STATE_LOOK.idle;

  lvl += (level - lvl) * 0.25;
  const thinking = state === "thinking";
  thinkF += ((thinking ? 1 : 0) - thinkF) * 0.03;
  const dt = lastT ? Math.min(100, t - lastT) : 16;
  lastT = t;
  waveT += dt * (1 - thinkF * 0.8); // Nachdenken: Ring bewegt sich in Zeitlupe
  look.open += (target.open - look.open) * 0.12;
  look.color = look.color.map((c, i) => c + (target.color[i] - c) * 0.08);
  idleBehaviour(t);
  if (gaze.until && t > gaze.until) lookAtUser();
  const gazeEase = 0.09 - thinkF * 0.065; // nachdenklich: keine schnellen Augenbewegungen
  gaze.x += (gaze.tx - gaze.x) * gazeEase;
  gaze.y += (gaze.ty - gaze.y) * gazeEase;
  if (mood.until && t > mood.until) { mood.target = 0; mood.until = 0; }
  mood.squint += (mood.target - mood.squint) * 0.1;

  // Blinzeln
  if (Math.random() < 0.003 && state !== "thinking") blink(1);
  let blinkF = 1;
  blinkQueue = blinkQueue.filter((b) => t - b < 180);
  for (const b of blinkQueue) {
    const p = (t - b) / 180;
    if (p >= 0) blinkF = Math.min(blinkF, Math.abs(Math.cos(p * Math.PI)));
  }

  const [r, g, b] = look.color.map(Math.round);
  const rgba = (a) => `rgba(${r},${g},${b},${a})`;

  // --- Schallwelle ---
  const rcx = cxBase + gaze.x * U * 3, rcy = cyBase + gaze.y * U * 3;
  const inner = 33 * U;
  const active = state === "speaking" || state === "listening" || hearing;
  for (let j = 0; j < BANDS; j++) {
    let want = 0;
    if (active && spectrum) {
      // logarithmisch verteilte Bänder über den Sprachbereich
      const from = Math.floor(spectrum.length * 0.02 * Math.pow(1.8, j));
      const to = Math.min(spectrum.length - 1, Math.floor(spectrum.length * 0.02 * Math.pow(1.8, j + 1)));
      let sum = 0;
      for (let k = from; k <= to; k++) sum += spectrum[k];
      want = sum / Math.max(1, to - from + 1) / 255;
    } else if (active) {
      want = lvl * (0.9 - j * 0.1);
    } else if (thinking) {
      // Nachdenken: der Ring verformt sich langsam, als würde er etwas laden
      want = 0.12 + 0.12 * (0.5 + 0.5 * Math.sin(waveT / 1500 + BAND_PHASE[j] * 2));
    }
    bandLv[j] += (want - bandLv[j]) * (want > bandLv[j] ? 0.35 : 0.12);
  }
  const energy = bandLv.reduce((x, y) => x + y, 0) / BANDS;
  // Ruhe: kaum sichtbar. Zuhören: leuchtet erst auf, wenn er dich wirklich hört.
  const wantGlow = thinking ? 0.55 : active ? Math.min(1, 0.08 + energy * 2.2) : 0.06;
  // Er spricht: der äußere Ring vibriert ganz leicht
  const vib = (state === "listening" || hearing) ? Math.min(1, energy * 3) : 0;
  waveGlow += (wantGlow - waveGlow) * 0.08;
  const N = 160;
  for (let layer = 2; layer >= 0; layer--) {
    const dir = layer % 2 ? -1 : 1;
    ctx.beginPath();
    for (let k = 0; k <= N; k++) {
      const a = (k / N) * Math.PI * 2;
      let d = 0;
      for (let j = 0; j < BANDS; j++) {
        d += bandLv[j] * Math.sin(a * (j + 2) + dir * waveT / (700 + j * 180) + BAND_PHASE[j] + layer);
      }
      const jitter = layer === 2 ? vib * 0.6 * Math.sin(a * 23 + t / 28) : 0;
      const r = inner + layer * 1.8 * U + d * U * (5.5 - layer * 1.4) + Math.sin(waveT / 1800 + a * 2) * 0.25 * U + jitter * U;
      const x = rcx + Math.cos(a) * r, y = rcy + Math.sin(a) * r;
      if (k === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
    }
    ctx.closePath();
    ctx.lineWidth = (layer === 0 ? 0.7 : 0.4) * U;
    ctx.strokeStyle = rgba(waveGlow * (layer === 0 ? 0.95 : 0.4 - layer * 0.1));
    ctx.shadowColor = rgba(waveGlow * 0.8);
    ctx.shadowBlur = layer === 0 ? 4 * U * waveGlow : 0;
    ctx.stroke();
  }
  ctx.shadowBlur = 0;
  // --- Augen ---
  const eyeW = 13 * U, baseH = 21 * U, gap = 6 * U;
  const ex = cxBase + gaze.x * 8 * U, ey = cyBase + gaze.y * 6 * U;
  const speak = state === "speaking" ? 1 - lvl * 0.18 : 1;
  const listen = state === "listening" ? 1 + lvl * 0.1 : 1;
  for (const side of [-1, 1]) {
    // Perspektive: das Auge in Blickrichtung wird minimal größer
    const persp = 1 + side * gaze.x * 0.07;
    // Nachdenklich: das Auge zur Blickseite größer, das andere etwas kleiner und leicht zusammengekniffen
    const towards = Math.sign(gaze.x || 1) === side ? 1 : -1;
    const ponder = 1 + towards * 0.1 * thinkF;
    const wE = eyeW * persp * (1 + towards * 0.04 * thinkF);
    const hE = Math.max(1.2 * U, baseH * look.open * blinkF * speak * listen * persp * ponder * (1 - mood.squint * 0.45));
    const x = ex + side * (gap / 2 + eyeW / 2) - wE / 2;
    const yMid = ey + mood.squint * baseH * 0.12;
    const y = yMid - hE / 2;
    ctx.shadowColor = rgba(0.6 + lvl * 0.3);
    ctx.shadowBlur = 5 * U + lvl * 4 * U;
    const grad = ctx.createLinearGradient(0, y, 0, y + hE);
    grad.addColorStop(0, `rgba(${Math.min(255, r + 70)},${Math.min(255, g + 20)},255,1)`);
    grad.addColorStop(1, rgba(0.95));
    ctx.fillStyle = grad;
    roundRect(x, y, wE, hE, Math.min(4.5 * U, hE / 2, wE / 2));
  }
  ctx.shadowBlur = 0;
  requestAnimationFrame(drawEyes);
}

function roundRect(x, y, w, h, r) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.arcTo(x + w, y, x + w, y + h, r);
  ctx.arcTo(x + w, y + h, x, y + h, r);
  ctx.arcTo(x, y + h, x, y, r);
  ctx.arcTo(x, y, x + w, y, r);
  ctx.closePath();
  ctx.fill();
}

const STATUS = {
  idle: () => (settings && settings.listen_mode === "immer" ? `„${cap(settings.wake_word)}“` : ""),
  listening: () => "hört zu",
  thinking: () => "denkt",
  speaking: () => "",
};
// Leuchtender Rand: hoert (grün-türkis, pulsiert mit der Stimme), erkennt (gelb), denkt (lila),
// verstanden (grün, kurz), nicht (rot, kurz: bitte nochmal). null = aus.
const edgeEl = document.getElementById("edge");
let edgeTimer = null;
const EDGE_HINT = { erkennt: "erkennt …", verstanden: "verstanden", nicht: "nicht verstanden – bitte nochmal" };
function setPhase(p, ms = 0) {
  clearTimeout(edgeTimer);
  hearing = p === "hoert";
  if (!p) spectrum = state === "listening" || state === "speaking" ? spectrum : null;
  if (edgeEl) edgeEl.classList.remove("on"); // kein leuchtender Fensterrand mehr: der Ring um die Augen zeigt alles
  if (p && EDGE_HINT[p]) statusEl.textContent = EDGE_HINT[p];
  edgeTimer = null;
  if (ms) edgeTimer = setTimeout(() => { edgeTimer = null; setPhase(phaseFor(state)); if (state === "idle") statusEl.textContent = STATUS.idle(); }, ms);
}
const phaseFor = (s) => (s === "listening" ? "hoert" : s === "thinking" ? "denkt" : null);
function edgeLevel(l) { if (edgeEl) edgeEl.style.setProperty("--edge-level", Math.min(1, l).toFixed(2)); }

function setState(s) {
  state = s;
  if (!edgeTimer || s !== "idle") setPhase(phaseFor(s));
  statusEl.textContent = novaWhere === "handy" && s === "idle" ? "auf deinem Handy · „Nova switch PC“" : STATUS[s]();
  micBtn.classList.toggle("active", s === "listening");
  invoke("set_busy", { busy: s !== "idle" }).catch(() => {});
}

// ---------------------------------------------------------------------------
// Untertitel statt Chatverlauf
// ---------------------------------------------------------------------------
let captionTimer = null;
function caption(who, text) {
  if (who === "user" && text) lookAtUser();
  const el = who === "user" ? $("#caption-user") : $("#caption-nova");
  el.style.opacity = 1;
  el.textContent = text;
  if (who === "nova") {
    clearTimeout(captionTimer);
    captionTimer = setTimeout(() => {
      $("#caption-nova").style.opacity = 0;
      $("#caption-user").style.opacity = 0;
    }, Math.max(8000, text.length * 90));
  }
}

function toast(text, ms = 5000) {
  const el = $("#toast");
  el.textContent = text;
  el.classList.add("show");
  clearTimeout(toast._t);
  toast._t = setTimeout(() => el.classList.remove("show"), ms);
}

// Ein Handy im WLAN möchte sich koppeln (ohne Code): fragen, er sagt „ja“ oder klickt
let pairAsk = null;
listen("nova-pair-request", (e) => {
  const device = (e.payload && e.payload.geraet) || "Handy";
  const zahl = (e.payload && e.payload.zahl) || "";
  pairAsk = device;
  const card = $("#pair-ask") || Object.assign(document.createElement("div"), { id: "pair-ask" });
  card.className = "pair-ask";
  card.innerHTML = "";
  const p = document.createElement("p");
  p.textContent = `Dein Handy „${device}“ möchte sich mit mir verbinden. Auf dem Handy muss die Prüfzahl ${zahl} stehen. Nur erlauben, wenn sie gleich ist!`;
  const yes = Object.assign(document.createElement("button"), { textContent: "Erlauben" });
  const no = Object.assign(document.createElement("button"), { textContent: "Nein" });
  yes.onclick = () => answerPair(true);
  no.onclick = () => answerPair(false);
  card.append(p, yes, no);
  document.body.append(card);
  say(`Ein Handy möchte sich mit mir verbinden. Auf dem Handy muss die Zahl ${zahl.split("").join(" ")} stehen. Stimmt das?`);
  setTimeout(() => { if (pairAsk === device) answerPair(null); }, 120000);
});
async function answerPair(allow) {
  pairAsk = null;
  $("#pair-ask")?.remove();
  if (allow === null) return;
  await invoke("pair_answer", { allow }).catch(() => {});
  toast(allow ? "Erlaubt: Das Handy verbindet sich gerade." : "Abgelehnt.", 4000);
}

async function send(text, who = ME) {
  text = text.trim();
  if (!text) return;
  if (pairAsk && who.wer === "ich") {
    if (/^(ja|jo|klar|okay|ok|erlauben|erlaub|gerne|mach)\b/i.test(text)) { await answerPair(true); await say("Erledigt, dein Handy verbindet sich."); return "Erledigt."; }
    if (/^(nein|nee|ne|lieber nicht|nicht)\b/i.test(text)) { await answerPair(false); await say("Okay, abgelehnt."); return ""; }
  }
  caption("user", text);
  caption("nova", "");
  setPhase("verstanden");
  // „Nova switch Handy“: sofort Bescheid sagen, dann wechseln
  const target = who.wer === "ich" ? await invoke("switch_target", { text }).catch(() => null) : null;
  if (target === "handy" && novaWhere !== "handy") {
    caption("nova", "Alles klar, ich komme aufs Handy. Bis gleich!");
    await say("Alles klar, ich komme aufs Handy. Bis gleich!");
  }
  setState("thinking");
  resetStreamPlayer();
  // Dauert die Antwort, sofort kurz Bescheid sagen („Moment, ich schau kurz nach“) statt still zu laden –
  // aber nur, solange noch kein gestreamter Satz da ist.
  let finished = false, fillerP = null;
  const fillerTimer = target ? null : setTimeout(() => {
    if (!finished && !streamPlayer.sawAny) fillerP = sayFiller(text).then(() => { if (!finished && !streamPlayer.sawAny) setState("thinking"); });
  }, 850);
  streamPlayer.onFirst = () => clearTimeout(fillerTimer);
  // Wie sagt er es? (laut, schnell, müde …) – Nova bekommt das als Hinweis zur Frage
  if (who.wer === "ich" && lastBlob && Date.now() - lastBlob.at < 15000) {
    const b = lastBlob.blob; lastBlob = null;
    try { await invoke("tonfall", { pcmB64: await blobToPcm16(b), text }); } catch {}
  }
  try {
    // Fremde oder bekannte andere Stimme: Nova plaudert, lernt sie kennen, führt aber keine Befehle aus
    const reply = await (who.wer === "ich"
      ? invoke("ask", { text })
      : invoke("ask_guest", { text, name: who.name || null })
    ).finally(() => { finished = true; clearTimeout(fillerTimer); });
    if (fillerP) await fillerP;
    // Nicht an Nova gerichtet oder braucht keine Antwort: einfach still bleiben
    if (/^\(?\s*still\s*\)?\.?$/i.test((reply || "").trim())) {
      caption("nova", "");
      setState("idle");
      return "";
    }
    if (reply && reply.trim()) {
      caption("nova", reply);
      if (streamPlayer.sawAny) {
        // Nova hat die Antwort schon Satz für Satz gesprochen – auf das Ende-Signal warten, dann Abspielkette leeren
        await Promise.race([streamPlayer.endP, sleep(2000)]);
        await streamPlayer.tail;
        setState("idle");
      } else {
        await say(reply);
      }
    } else {
      const sorry = "Da kam gerade keine Antwort an. Sag es bitte nochmal.";
      caption("nova", sorry);
      await say(sorry);
    }
    return reply || "";
  } catch (e) {
    caption("nova", `Fehler: ${e}`);
    return "";
  } finally {
    streamPlayer.active = false;
    setState("idle");
    refreshLiveCards();
  }
}

// ---------------------------------------------------------------------------
// Whiteboard
// ---------------------------------------------------------------------------
const cardsEl = $("#cards");
const KICKER = { notiz: "Notiz", liste: "Liste", kalender: "Kalender", gedaechtnis: "Gedächtnis", ort: "Ort", hinweis: "Hinweis", link: "Link", boerse: "Börse · live", faehigkeit: "Neue Fähigkeit", aenderung: "Nova verändert sich" };
const REC = { taeglich: "täglich", woechentlich: "wöchentlich", monatlich: "monatlich", jaehrlich: "jährlich" };
const DAY_FMT = new Intl.DateTimeFormat("de-DE", { weekday: "long", day: "numeric", month: "long" });

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

// Karten erscheinen frei im Raum um Nova herum – der ganze Bildschirm ist das Whiteboard.
function faceGeometry() {
  const r = canvas.getBoundingClientRect();
  return { cx: r.left + r.width / 2, cy: r.top + r.height / 2, R: r.width * 0.42 };
}

function obstacles(except) {
  const list = [...cardsEl.children].filter((c) => c !== except && !c.classList.contains("leaving"))
    .map((c) => ({ x: c.offsetLeft, y: c.offsetTop, w: c.offsetWidth, h: c.offsetHeight }));
  const cap = $(".captions").getBoundingClientRect();
  if ($("#caption-nova").textContent) list.push({ x: cap.left, y: cap.top, w: cap.width, h: cap.height });
  return list;
}

const overlaps = (a, b, pad = 14) =>
  a.x < b.x + b.w + pad && a.x + a.w + pad > b.x && a.y < b.y + b.h + pad && a.y + a.h + pad > b.y;

function hitsFace(rect, face) {
  const nx = Math.max(rect.x, Math.min(face.cx, rect.x + rect.w));
  const ny = Math.max(rect.y, Math.min(face.cy, rect.y + rect.h));
  return Math.hypot(nx - face.cx, ny - face.cy) < face.R + 10;
}

/** Sucht einen freien Platz möglichst nah bei Nova. */
function findSpot(w, h, except) {
  // Klein in der Ecke: Karten legen sich über Nova, leicht versetzt
  if (document.body.classList.contains("compact")) {
    const n = cardsEl.children.length - 1;
    return { x: 12, y: 44 + 14 * Math.max(0, n), w, h };
  }
  const face = faceGeometry();
  const W = window.innerWidth, H = window.innerHeight;
  const minX = 16, minY = 56, maxX = W - w - 16, maxY = H - h - 96;
  const taken = obstacles(except);
  const fits = (r) => !hitsFace(r, face) && !taken.some((o) => overlaps(r, o));
  // Ringe um Nova herum, rechts zuerst, dann links, dann oben/unten
  const angles = [0, 180, -30, 210, 30, 150, -60, 240, 60, 120, -90, 90];
  for (let ring = 0; ring < 5; ring++) {
    for (const deg of angles) {
      const a = (deg * Math.PI) / 180;
      const dist = face.R + 30 + ring * 70 + (Math.abs(Math.cos(a)) * w + Math.abs(Math.sin(a)) * h) / 2;
      const x = Math.min(maxX, Math.max(minX, face.cx + Math.cos(a) * dist - w / 2));
      const y = Math.min(maxY, Math.max(minY, face.cy + Math.sin(a) * dist - h / 2));
      const r = { x, y, w, h };
      if (fits(r)) return r;
    }
  }
  // Kein freier Platz: leicht versetzt stapeln
  const n = cardsEl.children.length;
  return { x: Math.min(maxX, minX + 24 * n), y: Math.min(maxY, minY + 24 * n), w, h };
}

/** Nova schaut zu einer Karte (danach wieder zu dir). */
function glanceAt(node, holdMs = 1500) {
  const face = faceGeometry();
  const dx = node.offsetLeft + node.offsetWidth / 2 - face.cx;
  const dy = node.offsetTop + node.offsetHeight / 2 - face.cy;
  const len = Math.hypot(dx, dy) || 1;
  lookAt(dx / len, (dy / len) * 0.8, holdMs);
}

function removeCard(id) {
  const c = cardsEl.querySelector(`[data-id="${CSS.escape(id)}"]`);
  if (!c) return;
  if (c._timer) clearInterval(c._timer);
  c.classList.add("leaving");
  setTimeout(() => c.remove(), 340);
}

function clearBoard() {
  [...cardsEl.children].forEach((c) => removeCard(c.dataset.id));
}

function makeDraggable(node) {
  let start = null;
  node.addEventListener("pointerdown", (e) => {
    if (e.target.closest("button, iframe, li, a")) return;
    start = { x: e.clientX, y: e.clientY, left: node.offsetLeft, top: node.offsetTop };
    node.setPointerCapture(e.pointerId);
    node.classList.add("dragging");
  });
  node.addEventListener("pointermove", (e) => {
    if (!start) return;
    node.style.left = `${start.left + e.clientX - start.x}px`;
    node.style.top = `${start.top + e.clientY - start.y}px`;
  });
  const end = () => { start = null; node.classList.remove("dragging"); };
  node.addEventListener("pointerup", end);
  node.addEventListener("pointercancel", end);
}

async function showCard(card) {
  const old = cardsEl.querySelector(`[data-id="${CSS.escape(card.id)}"]`);
  const node = el("article", `card ${card.type}`);
  node.dataset.id = card.id;
  node.dataset.type = card.type;
  node.dataset.days = card.days || 7;
  if (["ort", "kalender"].includes(card.type)) node.classList.add("wide");

  node.append(el("div", "kicker", KICKER[card.type] || card.type));
  if (card.title) node.append(el("h4", "", card.title));
  const close = el("button", "close", "✕");
  close.title = "Wegräumen";
  close.onclick = () => removeCard(card.id);
  node.append(close);
  const body = el("div", "content");
  node.append(body);

  // Antwort-Knöpfe: ein Klick kommt bei Nova an, als hätte er die Antwort gesagt
  if (Array.isArray(card.buttons) && card.buttons.length) {
    const row = el("div", "actions");
    card.buttons.forEach((label, i) => {
      const b = el("button", i === 0 ? "primary" : "ghost", label);
      b.onclick = () => {
        removeCard(card.id);
        send(`${label} (habe ich bei „${card.title || "deiner Frage"}“ angeklickt)`);
      };
      row.append(b);
    });
    node.append(row);
  }

  node.style.visibility = "hidden";
  cardsEl.append(node);
  await Promise.race([fillCard(node, card, body).catch(() => {}), sleep(1500)]);

  let spot;
  if (old) {
    spot = { x: old.offsetLeft, y: old.offsetTop };
    old.remove();
  } else {
    spot = findSpot(node.offsetWidth, node.offsetHeight, node);
  }
  node.style.left = `${spot.x}px`;
  node.style.top = `${spot.y}px`;

  // Aus Nova heraus aufploppen
  const face = faceGeometry();
  const fromX = face.cx - (spot.x + node.offsetWidth / 2);
  const fromY = face.cy - (spot.y + node.offsetHeight / 2);
  node.style.setProperty("--from", `translate(${fromX}px, ${fromY}px) scale(0.2)`);
  node.style.visibility = "";
  node.classList.add(old ? "refresh" : "spawn");
  makeDraggable(node);

  glanceAt(node);
  blink(1);
  if (card.type === "hinweis") setTimeout(() => removeCard(card.id), 25000);
}

async function fillCard(node, card, body) {
  body.innerHTML = "";
  switch (card.type) {
    case "notiz":
    case "hinweis":
      body.append(el("div", "body", card.text));
      break;
    case "liste": {
      const ul = el("ul", "checklist");
      for (const item of card.items || []) {
        const li = el("li", "", item);
        li.onclick = () => li.classList.toggle("done");
        ul.append(li);
      }
      body.append(ul);
      if (card.text) body.append(el("div", "body", card.text));
      break;
    }
    case "ort": {
      const frame = el("iframe", "map");
      frame.src = `https://www.google.com/maps?q=${encodeURIComponent(card.place)}&output=embed`;
      frame.loading = "lazy";
      frame.referrerPolicy = "no-referrer";
      body.append(frame);
      if (card.text) body.append(el("div", "body", card.text));
      break;
    }
    case "link": {
      if (card.text) body.append(el("div", "body", card.text));
      const btn = el("button", "open-link", `${new URL(card.url).hostname} öffnen →`);
      btn.onclick = () => invoke("open_url", { url: card.url }).catch((e) => toast(String(e)));
      body.append(btn);
      break;
    }
    case "kalender":
      await fillCalendar(body, Number(node.dataset.days) || 7);
      break;
    case "faehigkeit":
      fillApproval(body, card, "faehigkeit", card.url, "Freigeben");
      break;
    case "aenderung":
      fillApproval(body, card, "oberflaeche", "", "Übernehmen");
      break;
    case "gedaechtnis":
      await fillMemory(body);
      break;
    case "boerse":
      node.classList.add("wide");
      fillBoerse(node, body, card.text || "");
      break;
    default:
      body.append(el("div", "body", card.text || ""));
  }
}

// ---------------------------------------------------------------------------
// Live-Börsenticker: animierte Kurse, die sich von selbst aktualisieren
// ---------------------------------------------------------------------------
const nfmt = (x) => {
  const d = Math.abs(x) >= 100 ? 0 : Math.abs(x) >= 1 ? 2 : 4;
  return x.toLocaleString("de-DE", { minimumFractionDigits: d, maximumFractionDigits: d });
};
const CUR = { EUR: "€", USD: "$", GBP: "£" };

function fillBoerse(node, body, symbole) {
  const grid = el("div", "ticker");
  body.append(grid);
  body.append(el("div", "ticker-foot", "Kostenlose Quelle, leicht verzögert · keine Anlageberatung"));
  node._rows = {};   // label -> {row, priceEl, chgEl, spark, hist, shown}
  node._symbole = symbole;

  const tick = async () => {
    if (!node.isConnected) { clearInterval(node._timer); return; }
    let data;
    try { data = await invoke("markt_kurse", { symbole }); } catch { return; }
    if (!node.isConnected) return;
    for (const k of data) {
      let r = node._rows[k.label];
      if (!r) r = node._rows[k.label] = buildTickerRow(grid, k.label);
      if (k.preis > 0) updateTickerRow(r, k);
    }
    node._lastOk = Date.now();
  };
  tick();
  node._timer = setInterval(tick, 20000);
}

function buildTickerRow(grid, label) {
  const row = el("div", "tk");
  const name = el("div", "tk-name", label);
  const spark = document.createElement("canvas");
  spark.className = "tk-spark"; spark.width = 120; spark.height = 34;
  const right = el("div", "tk-right");
  const priceEl = el("div", "tk-price", "–");
  const chgEl = el("div", "tk-chg", "");
  right.append(priceEl, chgEl);
  row.append(name, spark, right);
  grid.append(row);
  return { row, priceEl, chgEl, spark, hist: [], shown: null };
}

function updateTickerRow(r, k) {
  const cur = CUR[k.waehrung] || k.waehrung || "";
  const prev = r.shown;
  r.shown = k.preis;
  // Zahl hochzählen (animiert)
  animateNumber(r.priceEl, prev == null ? k.preis : prev, k.preis, (v) => `${nfmt(v)} ${cur}`.trim());
  // Veränderung in Prozent, Farbe + Pfeil
  if (k.prozent !== 0 || k.vortag > 0) {
    const up = k.prozent >= 0.05, down = k.prozent <= -0.05;
    r.chgEl.textContent = `${up ? "▲" : down ? "▼" : "="} ${k.prozent >= 0 ? "+" : ""}${k.prozent.toLocaleString("de-DE", { minimumFractionDigits: 2, maximumFractionDigits: 2 })} %`;
    r.chgEl.className = "tk-chg " + (up ? "up" : down ? "down" : "flat");
  }
  // kurz aufblitzen, wenn sich der Preis geändert hat
  if (prev != null && Math.abs(k.preis - prev) > 1e-9) {
    r.row.classList.remove("flash-up", "flash-down");
    void r.row.offsetWidth;
    r.row.classList.add(k.preis >= prev ? "flash-up" : "flash-down");
  }
  // Sparkline weiterzeichnen (beim ersten Mal den Vortagsschluss als Startpunkt nehmen, damit sofort eine Linie da ist)
  if (r.hist.length === 0 && k.vortag > 0) r.hist.push(k.vortag);
  r.hist.push(k.preis);
  if (r.hist.length > 40) r.hist.shift();
  drawSpark(r.spark, r.hist, k.prozent);
}

function animateNumber(elm, from, to, fmt) {
  const t0 = performance.now(), dur = 650;
  const step = (t) => {
    const p = Math.min(1, (t - t0) / dur);
    const e = 1 - Math.pow(1 - p, 3);
    elm.textContent = fmt(from + (to - from) * e);
    if (p < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}

function drawSpark(cv, hist, prozent) {
  const ctx = cv.getContext("2d");
  const w = cv.width, h = cv.height, pad = 3;
  ctx.clearRect(0, 0, w, h);
  if (hist.length < 2) return;
  const lo = Math.min(...hist), hi = Math.max(...hist), span = hi - lo || 1;
  const x = (i) => pad + (i / (hist.length - 1)) * (w - 2 * pad);
  const y = (v) => h - pad - ((v - lo) / span) * (h - 2 * pad);
  const col = prozent >= 0.05 ? "#6bffb0" : prozent <= -0.05 ? "#ff6b84" : "#7fe8ff";
  // Fläche
  const grad = ctx.createLinearGradient(0, 0, 0, h);
  grad.addColorStop(0, col + "44"); grad.addColorStop(1, col + "00");
  ctx.beginPath(); ctx.moveTo(x(0), y(hist[0]));
  hist.forEach((v, i) => ctx.lineTo(x(i), y(v)));
  ctx.lineTo(x(hist.length - 1), h); ctx.lineTo(x(0), h); ctx.closePath();
  ctx.fillStyle = grad; ctx.fill();
  // Linie
  ctx.beginPath(); ctx.moveTo(x(0), y(hist[0]));
  hist.forEach((v, i) => ctx.lineTo(x(i), y(v)));
  ctx.strokeStyle = col; ctx.lineWidth = 1.5; ctx.lineJoin = "round"; ctx.stroke();
  // Punkt am Ende
  ctx.beginPath(); ctx.arc(x(hist.length - 1), y(hist[hist.length - 1]), 2.2, 0, 7); ctx.fillStyle = col; ctx.fill();
}

/** Nova hat sich selbst etwas geschrieben: der Nutzer gibt es mit einem Klick frei (nur hier, nie Nova selbst). */
function fillApproval(body, card, kind, name, okLabel) {
  body.append(el("div", "body", card.text || ""));
  if (card.code) {
    const details = el("details", "code");
    details.append(el("summary", "", "Code ansehen"), el("pre", "", card.code));
    body.append(details);
  }
  const row = el("div", "actions");
  const ok = el("button", "primary", okLabel);
  const no = el("button", "ghost", "Verwerfen");
  const done = (msg) => { toast(msg, 3000); removeCard(card.id); };
  // Nova soll merken, was er gedrückt hat, ohne dass er es sagen muss
  const tell = (what) => send(`(Ich habe bei „${card.title || name}“ gerade auf „${what}“ gedrückt.)`);
  ok.onclick = () => invoke("approve_change", { kind, name })
    .then(() => { done(kind === "faehigkeit" ? "Freigegeben. Nova kann sie jetzt benutzen." : "Übernommen."); tell(okLabel); })
    .catch((e) => toast(String(e)));
  no.onclick = () => invoke("reject_change", { kind, name }).then(() => { done("Verworfen."); tell("Verwerfen"); }).catch((e) => toast(String(e)));
  row.append(no, ok);
  body.append(row);
}

async function fillCalendar(body, days) {
  const occ = await invoke("list_events", { days });
  body.innerHTML = "";
  if (!occ.length) { body.append(el("div", "empty", "Nichts geplant.")); return; }
  const rows = el("div", "rows");
  let lastDay = "";
  for (const o of occ) {
    const d = new Date(o.start);
    const day = DAY_FMT.format(d);
    if (day !== lastDay) { rows.append(el("div", "day", day)); lastDay = day; }
    const r = el("div", "r");
    r.append(el("span", "t", o.kind === "geburtstag" ? "🎂" : d.toTimeString().slice(0, 5)));
    const w = el("span", "w", o.title);
    const meta = [o.kind !== "termin" && o.kind !== "geburtstag" ? o.kind : "", REC[o.recurrence] || ""].filter(Boolean).join(" · ");
    if (meta) w.append(el("small", "", meta));
    const x = el("button", "x", "✕");
    x.title = "Löschen";
    x.onclick = async () => {
      if (confirm(`„${o.title}“ löschen (inkl. Wiederholungen)?`)) {
        await invoke("delete_event", { id: o.event_id });
        refreshLiveCards();
      }
    };
    r.append(w, x);
    rows.append(r);
  }
  body.append(rows);
}

async function fillMemory(body) {
  const [facts, focus] = await Promise.all([invoke("list_facts"), invoke("get_focus")]);
  body.innerHTML = "";
  const rows = el("div", "rows");
  if (focus) {
    rows.append(el("div", "day", "Aktueller Fokus"));
    rows.append(el("div", "r", focus));
  }
  let cat = "";
  for (const f of facts) {
    if (f.category !== cat) { rows.append(el("div", "day", f.category)); cat = f.category; }
    const r = el("div", "r");
    const x = el("button", "x", "✕");
    x.title = "Vergessen";
    x.onclick = async () => { await invoke("forget_fact", { id: f.id }); refreshLiveCards(); };
    r.append(el("span", "w", f.content), x);
    rows.append(r);
  }
  if (!facts.length && !focus) body.append(el("div", "empty", "Noch nichts. Erzähl Nova von dir."));
  else body.append(rows);
}

/** Kalender- und Gedächtnis-Karten nach Änderungen neu laden. */
function refreshLiveCards() {
  for (const node of cardsEl.querySelectorAll('[data-type="kalender"], [data-type="gedaechtnis"]')) {
    const body = node.querySelector(".content");
    if (node.dataset.type === "kalender") fillCalendar(body, Number(node.dataset.days) || 7).catch(() => {});
    else fillMemory(body).catch(() => {});
  }
}

listen("nova-board", (e) => {
  const ev = e.payload;
  if (ev.action === "show") {
    // Börse und Welt-Netz öffnen das große Vollbild-Cockpit statt einer kleinen Karte
    if (ev.type === "boerse") openCockpit("markt", ev.text || "");
    else if (ev.type === "welt") openCockpit("welt", ev.text || "");
    else if (ev.type === "wetter") openCockpit("welt", "wetter");
    else if (ev.type === "gehirn") openBrain();
    else showCard(ev);
  } else if (ev.action === "remove") {
    if (ev.id === "boerse" || ev.id === "welt" || ev.id === "wetter") closeCockpit();
    else if (ev.id === "gehirn") closeBrain();
    else removeCard(ev.id);
  } else if (ev.action === "clear") { closeCockpit(); closeBrain(); clearBoard(); }
});

// ---------------------------------------------------------------------------
// „Zeig mir dein Gehirn“: 3D-Neon-Netz von Novas Modulen (Welt-Netz, Märkte, was er über dich/andere
// weiß, Kalender, Fähigkeiten) um ein leuchtendes Gehirn. Drüberfahren = Info ploppt auf, Mausrad = zoomen.
// ---------------------------------------------------------------------------
const brainEl = $("#brain"), brainCanvas = $("#brain-canvas"), brainCtx = brainCanvas.getContext("2d");
let brainRAF = null, brainZoom = 1, brainRot = 0, brainHover = -1, brainMouse = { x: -1, y: -1 };
// Die Bereiche: Wichtigkeit (imp 0..1 – wichtig = näher am Kern), Farbe, Kurzname und ein Text, der beim
// Drüberfahren aufploppt (wird mit echten Zahlen gefüllt). Reihenfolge nach Wichtigkeit.
const BRAIN_NODES = [
  { key: "ueberdich", name: "Über dich",       imp: 0.95, color: "255,205,110", text: "Was ich mir über dich gemerkt habe.", sub: "" },
  { key: "content",   name: "Content Creation", imp: 0.80, color: "127,232,255", text: "Videos schneiden, Stream, OBS, Social – dein kreativer Bereich.", sub: "Video-Studio, OBS, VTube" },
  { key: "finanzen",  name: "Finanzen",         imp: 0.72, color: "110,255,180", text: "Kurse, Charts und Bewegungen – DAX, S&P, Krypto, Gold …", sub: "9 Werte, Intraday" },
  { key: "ueberandere", name: "Über andere",    imp: 0.55, color: "255,150,200", text: "Menschen in deinem Umfeld, die ich kennengelernt habe.", sub: "" },
  { key: "kalender",  name: "Kalender",         imp: 0.50, color: "180,160,255", text: "Deine Termine und Erinnerungen.", sub: "" },
  { key: "welt",      name: "Welt-Netz",        imp: 0.44, color: "150,200,255", text: "Nachrichten aus aller Welt, verortet auf dem Globus.", sub: "Politik & Unternehmen, live" },
  { key: "skills",    name: "Fähigkeiten",      imp: 0.40, color: "255,140,110", text: "Was ich am PC für dich tun kann – und selbst dazulernen.", sub: "Computer, Discord, Skills" },
];
// Feste 3D-Richtungen (Fibonacci-Kugel), gut verteilt – skaliert je nach Wichtigkeit (wichtig = näher).
const BRAIN_DIRS = BRAIN_NODES.map((_, i) => {
  const n = BRAIN_NODES.length, gold = Math.PI * (3 - Math.sqrt(5));
  const y = 1 - (i / (n - 1)) * 2, r = Math.sqrt(Math.max(0, 1 - y * y)), a = i * gold;
  return { x: Math.cos(a) * r, y: y * 0.82, z: Math.sin(a) * r };
});

async function openBrain() {
  app.classList.add("brain-open");
  brainEl.classList.add("open");
  brainEl.setAttribute("aria-hidden", "false");
  setState("idle");
  brainZoom = 1; brainHover = -1;
  sizeBrain();
  loadBrainData();
  if (!brainRAF) drawBrain();
}
function closeBrain() {
  if (!brainEl.classList.contains("open")) return;
  brainEl.classList.remove("open");
  brainEl.setAttribute("aria-hidden", "true");
  app.classList.remove("brain-open");
  $("#brain-pop").hidden = true;
  if (brainRAF) { cancelAnimationFrame(brainRAF); brainRAF = null; }
}
$("#brain-close").onclick = closeBrain;
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && brainEl.classList.contains("open")) closeBrain(); });

function sizeBrain() {
  const r = brainCanvas.getBoundingClientRect();
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  brainCanvas.width = Math.max(1, Math.round(r.width * dpr));
  brainCanvas.height = Math.max(1, Math.round(r.height * dpr));
  brainCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
  brainCanvas._w = r.width; brainCanvas._h = r.height;
}
window.addEventListener("resize", () => { if (brainEl.classList.contains("open")) sizeBrain(); });

// Echte Zahlen holen, damit sich Nova „selbst kennt“ (lokal, schnell)
async function loadBrainData() {
  try {
    const facts = await invoke("list_facts").catch(() => []);
    const persons = facts.filter((f) => /person|mensch|freund|familie|kontakt/i.test(f.category || ""));
    const about = facts.filter((f) => !persons.includes(f));
    setBrainText("ueberdich",
      about.length === 1 ? "Eine Sache über dich gemerkt." : `${about.length} Dinge über dich gemerkt.`,
      about.slice(0, 3).map((f) => f.content).join(" · "));
    setBrainText("ueberandere",
      persons.length === 0 ? "Noch niemanden kennengelernt."
        : persons.length === 1 ? "1 Person in deinem Umfeld."
        : `${persons.length} Personen in deinem Umfeld.`,
      persons.slice(0, 3).map((f) => f.content).join(" · "));
  } catch {}
  try {
    const ev = await invoke("list_events", { days: 14 }).catch(() => []);
    const next = ev[0];
    setBrainText("kalender",
      ev.length === 1 ? "1 Termin in den nächsten 14 Tagen." : `${ev.length} Termine in den nächsten 14 Tagen.`,
      next ? `Als Nächstes: ${next.title || next.titel || ""}` : "");
  } catch {}
}
function setBrainText(key, text, sub) {
  const n = BRAIN_NODES.find((x) => x.key === key);
  if (n) { n.text = text; if (sub !== undefined) n.sub = sub; }
}

brainCanvas.addEventListener("mousemove", (e) => {
  const r = brainCanvas.getBoundingClientRect();
  brainMouse = { x: e.clientX - r.left, y: e.clientY - r.top };
});
brainCanvas.addEventListener("mouseleave", () => { brainMouse = { x: -1, y: -1 }; });
brainCanvas.addEventListener("wheel", (e) => {
  e.preventDefault();
  brainZoom = Math.min(2.4, Math.max(0.7, brainZoom * (e.deltaY < 0 ? 1.12 : 0.9)));
}, { passive: false });

const NX_CY = "120,220,255";   // Cyan-Grundton des Nexus (wie auf den Bildern)
function drawBrain() {
  brainRAF = requestAnimationFrame(drawBrain);
  const w = brainCanvas._w || 1, h = brainCanvas._h || 1;
  const ts = performance.now() / 1000;
  brainRot += 0.0012;
  brainCtx.clearRect(0, 0, w, h);
  const cx = w * 0.5, cy = h * 0.5, R = Math.min(w, h) * 0.4 * brainZoom;

  // Ein Punkt der Einheitskugel (lat/lon) → gedreht (um Y + Kippung X) → auf den Bildschirm projiziert
  const cosY = Math.cos(brainRot), sinY = Math.sin(brainRot);
  const tiltX = 0.5, cosX = Math.cos(tiltX), sinX = Math.sin(tiltX);
  const sphere = (lat, lon) => {
    const cl = Math.cos(lat), x = cl * Math.cos(lon), y = Math.sin(lat), z = cl * Math.sin(lon);
    const rx = x * cosY + z * sinY, rz = -x * sinY + z * cosY;
    const fy = y * cosX - rz * sinX, fz = y * sinX + rz * cosX;
    return { x: cx + rx * R, y: cy + fy * R, depth: (fz + 1.3) / 2.3 };
  };

  // 1) Drahtgitter-Kugel: Breiten- und Längenkreise + kleine Knoten-Quadrate an den Kreuzungen (vernetzt, nicht Feuerwerk)
  for (let la = -60; la <= 60; la += 20) {
    const lat = la * Math.PI / 180; let prev = null;
    for (let lo = 0; lo <= 360; lo += 10) {
      const p = sphere(lat, lo * Math.PI / 180);
      if (prev) { brainCtx.beginPath(); brainCtx.moveTo(prev.x, prev.y); brainCtx.lineTo(p.x, p.y); brainCtx.strokeStyle = `rgba(${NX_CY},${0.05 + Math.min(prev.depth, p.depth) * 0.2})`; brainCtx.lineWidth = 1; brainCtx.stroke(); }
      prev = p;
    }
  }
  for (let lo = 0; lo < 360; lo += 20) {
    const lon = lo * Math.PI / 180; let prev = null;
    for (let la = -82; la <= 82; la += 8) {
      const p = sphere(la * Math.PI / 180, lon);
      if (prev) { brainCtx.beginPath(); brainCtx.moveTo(prev.x, prev.y); brainCtx.lineTo(p.x, p.y); brainCtx.strokeStyle = `rgba(${NX_CY},${0.04 + Math.min(prev.depth, p.depth) * 0.16})`; brainCtx.lineWidth = 1; brainCtx.stroke(); }
      prev = p;
    }
  }
  for (let la = -60; la <= 60; la += 20) for (let lo = 0; lo < 360; lo += 20) {
    const p = sphere(la * Math.PI / 180, lo * Math.PI / 180);
    const s = 1.4 + p.depth * 1.8; brainCtx.fillStyle = `rgba(${NX_CY},${0.1 + p.depth * 0.45})`;
    brainCtx.fillRect(p.x - s / 2, p.y - s / 2, s, s);
  }
  brainCtx.beginPath(); brainCtx.arc(cx, cy, R, 0, 7); brainCtx.strokeStyle = `rgba(${NX_CY},0.24)`; brainCtx.lineWidth = 1.2; brainCtx.stroke();

  // 2) Konzentrische HUD-Ringe + Tick-Quadrate (flach, leicht gegenläufig – der „Technik“-Look)
  drawHudRings(cx, cy, R, ts);

  // 3) Bereiche nach Wichtigkeit: ruhiger Kreis, Radius = Wichtigkeit (wichtig = näher am Kern), Speichen als Teil der Struktur
  const pts = BRAIN_NODES.map((n, i) => {
    const ang = (i / BRAIN_NODES.length) * Math.PI * 2 - Math.PI / 2 + Math.sin(ts * 0.15) * 0.03;
    const rr = (0.9 - n.imp * 0.56) * R;
    return { n, i, x: cx + Math.cos(ang) * rr, y: cy + Math.sin(ang) * rr, ang };
  });
  for (const p of pts) {
    const active = p.i === brainHover;
    brainCtx.beginPath();
    brainCtx.moveTo(cx + Math.cos(p.ang) * R * 0.13, cy + Math.sin(p.ang) * R * 0.13);
    brainCtx.lineTo(p.x, p.y);
    brainCtx.strokeStyle = `rgba(${p.n.color},${active ? 0.65 : 0.28})`; brainCtx.lineWidth = active ? 1.6 : 1; brainCtx.stroke();
  }
  brainHover = -1; let best = 30 * 30;
  for (const p of pts) { const dx = p.x - brainMouse.x, dy = p.y - brainMouse.y, d = dx * dx + dy * dy; if (d < best) { best = d; brainHover = p.i; } }
  // Marker: Quadrat (45° gedreht) + dünner Ring + winziger Kern – KEIN leuchtender Punkt, KEIN großer Halo
  for (const p of pts) {
    const col = p.n.color, active = p.i === brainHover;
    const s = (active ? 12 : 7.5) + p.n.imp * 4;
    brainCtx.save(); brainCtx.translate(p.x, p.y); brainCtx.rotate(Math.PI / 4);
    brainCtx.strokeStyle = `rgba(${col},${active ? 1 : 0.8})`; brainCtx.lineWidth = 1.6; brainCtx.strokeRect(-s / 2, -s / 2, s, s);
    brainCtx.restore();
    brainCtx.beginPath(); brainCtx.arc(p.x, p.y, s * 0.92, 0, 7); brainCtx.strokeStyle = `rgba(${col},${active ? 0.7 : 0.38})`; brainCtx.lineWidth = 1; brainCtx.stroke();
    brainCtx.beginPath(); brainCtx.arc(p.x, p.y, 1.6, 0, 7); brainCtx.fillStyle = `rgba(${col},0.95)`; brainCtx.fill();
    brainCtx.font = `${active ? 13 : 12}px system-ui, sans-serif`;
    brainCtx.fillStyle = `rgba(233,243,255,${active ? 0.95 : 0.68})`; brainCtx.textAlign = "center";
    brainCtx.fillText(p.n.name, p.x, p.y - s - 7);
  }

  // 4) Kern (Iris) + Augen – Augen tauchen erst beim Reinzoomen auf
  drawNexusCore(cx, cy, R, ts, brainZoom);

  // Pop-up beim Drüberfahren
  const pop = $("#brain-pop");
  if (brainHover >= 0) {
    const p = pts.find((q) => q.i === brainHover), n = p.n;
    pop.innerHTML = "";
    const name = el("div", "bp-name", n.name); name.style.color = `rgb(${n.color})`;
    pop.append(name, el("div", "bp-text", n.text));
    if (n.sub) pop.append(el("div", "bp-sub", n.sub));
    pop.hidden = false;
    const px = Math.min(w - 310, p.x + 18), py = Math.min(h - 130, Math.max(10, p.y - 10));
    pop.style.left = px + "px"; pop.style.top = py + "px";
  } else {
    pop.hidden = true;
  }
  window.__brainPts = pts.map((p) => ({ x: p.x, y: p.y, name: p.n.name }));
}

// Konzentrische HUD-Ringe (teils gestrichelt, leicht drehend) + umlaufende Tick-Quadrate
function drawHudRings(cx, cy, R, ts) {
  brainCtx.save();
  const rings = [{ r: 0.3, dash: [4, 9], sp: 0.07 }, { r: 0.48, dash: [2, 7], sp: -0.05 }, { r: 0.66, dash: [12, 10], sp: 0.03 }, { r: 0.82, dash: [1, 12], sp: -0.02 }];
  for (const g of rings) {
    brainCtx.beginPath(); brainCtx.setLineDash(g.dash); brainCtx.lineDashOffset = ts * g.sp * 60;
    brainCtx.arc(cx, cy, R * g.r, 0, 7); brainCtx.strokeStyle = `rgba(${NX_CY},0.28)`; brainCtx.lineWidth = 1; brainCtx.stroke();
  }
  brainCtx.setLineDash([]);
  const tr = R * 0.48;
  for (let a = 0; a < 360; a += 15) {
    const rad = a * Math.PI / 180 + ts * 0.05, x = cx + Math.cos(rad) * tr, y = cy + Math.sin(rad) * tr;
    brainCtx.fillStyle = `rgba(${NX_CY},0.5)`; brainCtx.fillRect(x - 1.3, y - 1.3, 2.6, 2.6);
  }
  brainCtx.restore();
}

// Der Kern: kleine Iris-Ringe + sanftes Glühen; die Augen werden erst beim Reinzoomen sichtbar
function drawNexusCore(cx, cy, R, ts, zoom) {
  const coreR = R * 0.12;
  brainCtx.strokeStyle = `rgba(${NX_CY},0.6)`; brainCtx.lineWidth = 1.4;
  brainCtx.beginPath(); brainCtx.arc(cx, cy, coreR, 0, 7); brainCtx.stroke();
  brainCtx.strokeStyle = `rgba(${NX_CY},0.3)`; brainCtx.lineWidth = 1;
  brainCtx.beginPath(); brainCtx.arc(cx, cy, coreR * 1.5, 0, 7); brainCtx.stroke();
  const g = brainCtx.createRadialGradient(cx, cy, 0, cx, cy, coreR);
  g.addColorStop(0, "rgba(190,240,255,0.5)"); g.addColorStop(1, "rgba(120,200,255,0)");
  brainCtx.beginPath(); brainCtx.arc(cx, cy, coreR, 0, 7); brainCtx.fillStyle = g; brainCtx.fill();
  // Augen nur beim Reinzoomen (ab Zoom ~1.5, voll bei ~2.2)
  const eyeA = Math.max(0, Math.min(1, (zoom - 1.5) / 0.7));
  if (eyeA > 0.02) drawNexusEyes(cx, cy, coreR, ts, eyeA);
}

// Zwei Augen im Kern: abgerundete RECHTECKE (keine langgezogenen Kreise), klein, blinzeln ab und zu
function drawNexusEyes(cx, cy, coreR, ts, alpha) {
  const ew = coreR * 0.4, eh = coreR * 0.82, gap = coreR * 0.5, rC = ew * 0.34;
  const blink = (ts % 5) > 4.85 ? 0.12 : 1;
  brainCtx.save(); brainCtx.globalAlpha = alpha;
  brainCtx.shadowColor = "rgba(127,232,255,0.9)"; brainCtx.shadowBlur = 14; brainCtx.fillStyle = "rgba(215,246,255,0.96)";
  for (const s of [-1, 1]) {
    const ex = cx + s * gap, ht = eh * blink;
    brainCtx.beginPath();
    if (brainCtx.roundRect) brainCtx.roundRect(ex - ew / 2, cy - ht / 2, ew, ht, rC);
    else brainCtx.rect(ex - ew / 2, cy - ht / 2, ew, ht);
    brainCtx.fill();
  }
  brainCtx.restore();
}

$("#btn-board").onclick = () => {
  if (cardsEl.children.length) { clearBoard(); return; }
  showCard({ id: "kalender-uebersicht", type: "kalender", title: "Die nächsten 14 Tage", days: 14 });
  showCard({ id: "gedaechtnis", type: "gedaechtnis", title: "Was ich über dich weiß" });
};

// ---------------------------------------------------------------------------
// Vollbild-Cockpit: Welt-Netz (drehender Globus mit News) + Märkte (lebendiges Board)
// ---------------------------------------------------------------------------
const ckEl = $("#cockpit"), ckCanvas = $("#ck-canvas"), ckSide = $("#ck-side"), ckLabel = $("#ck-label");
const ckGrid = $("#ck-grid"), ckFocusEl = $("#ck-focus");
const ckCtx = ckCanvas.getContext("2d");
let ckRaster = [], ckWetter = null;
let ckMode = "welt", ckRAF = null, ckTimer = null, ckRot = 0, ckTargetRot = null, ckTilt = 0.35;
let ckNews = [], ckQuotes = [], ckSel = 0, ckActive = -1, ckSeries = null, ckSeriesFor = "", ckCycleAt = 0;
const HOME = { lat: 51.2, lon: 10.4 }; // Deutschland = Ausgangspunkt der Signal-Linien

function openCockpit(mode, arg) {
  ckMode = mode === "markt" ? "markt" : "welt";
  ckArg = arg || "";
  ckWeatherMode = ckMode === "welt" && /wetter|weather|südtirol|suedtirol/i.test(ckArg);
  if (ckWeatherMode) ckArg = "";
  app.classList.add("cockpit-open");
  ckEl.classList.add("open");
  ckEl.setAttribute("aria-hidden", "false");
  setState("idle");
  ckLabel.textContent = ckMode === "markt" ? "AKTIEN // MÄRKTE" : ckWeatherMode ? "WETTER // SÜDTIROL" : "SATELLIT // WELT‑NETZ";
  ckSeriesFor = ""; ckActive = -1; ckTargetRot = null;
  const markt = ckMode === "markt";
  ckCanvas.hidden = markt; ckFocusEl.hidden = markt; ckGrid.hidden = !markt;
  // Wetter wird direkt auf der Karte gezeigt (Overlay), die Seitenleiste bleibt dann leer
  const wx = $("#ck-wx"); if (wx) wx.hidden = !ckWeatherMode;
  ckSide.hidden = ckWeatherMode;
  // Wetter: direkt reinzoomen – schon vorgezoomt starten, der Rest läuft weich nach
  ckZoom = ckWeatherMode ? 1.9 : 1;
  if (markt && ckRAF) { cancelAnimationFrame(ckRAF); ckRAF = null; }
  sizeCk();
  loadCkData();
  if (ckTimer) clearInterval(ckTimer);
  ckTimer = setInterval(loadCkData, markt ? 30000 : 45000);
  if (!markt && !ckRAF) ckLoop();
}
let ckArg = "";

function closeCockpit() {
  if (!ckEl.classList.contains("open")) return;
  ckEl.classList.remove("open");
  ckEl.setAttribute("aria-hidden", "true");
  app.classList.remove("cockpit-open");
  if (ckTimer) { clearInterval(ckTimer); ckTimer = null; }
  if (ckRAF) { cancelAnimationFrame(ckRAF); ckRAF = null; }
}

$("#ck-close").onclick = closeCockpit;
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && ckEl.classList.contains("open")) closeCockpit(); });

function sizeCk() {
  const r = ckCanvas.getBoundingClientRect();
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  ckCanvas.width = Math.max(1, Math.round(r.width * dpr));
  ckCanvas.height = Math.max(1, Math.round(r.height * dpr));
  ckCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ckCanvas._w = r.width; ckCanvas._h = r.height;
}
window.addEventListener("resize", () => { if (ckEl.classList.contains("open")) sizeCk(); });

async function loadCkData() {
  try {
    if (ckMode === "welt" && ckWeatherMode) {
      try { ckWetter = await invoke("wetter"); } catch {}
      renderWetterMap(); setFocus(-1); $("#ck-focus").classList.remove("show");
    } else if (ckMode === "welt") {
      ckNews = await invoke("welt_news", { thema: ckArg || null }) || [];
      renderNewsSide();
    } else {
      ckRaster = await invoke("markt_raster", { symbole: ckArg || null }) || [];
      ckQuotes = ckRaster.map((v) => ({ label: v.label, preis: v.preis, vortag: v.vortag, waehrung: v.waehrung, prozent: v.prozent }));
      renderMarktGrid();
      renderMarktSide();
    }
  } catch {}
}

async function loadSeries() {
  const q = ckQuotes[ckSel];
  if (!q || ckSeriesFor === q.label) return;
  ckSeriesFor = q.label;
  try { ckSeries = await invoke("markt_verlauf", { symbol: q.label }); } catch { ckSeries = null; }
}

function renderNewsSide() {
  ckSide.className = "ck-side welt";
  ckSide.innerHTML = "";
  ckSide.append(el("h5", "", "Schlagzeilen · live"));
  ckNews.forEach((n, i) => {
    const row = el("div", "nitem" + (n.verortet ? " geo" : ""));
    row.style.animationDelay = `${Math.min(i, 8) * 55}ms`;
    if (n.bild) {
      const im = el("div", "nimg");
      const img = new Image();
      img.referrerPolicy = "no-referrer"; img.loading = "lazy";
      img.onload = () => im.classList.add("ready");
      img.onerror = () => im.remove();
      img.src = n.bild; im.append(img); row.append(im);
    }
    const body = el("div", "nbody");
    const head = el("div", "nhead");
    head.append(el("span", "ndot" + (n.konflikt ? " kon" : "")));
    if (n.region) head.append(el("span", "nr" + (n.konflikt ? " kon" : ""), n.region));
    if (n.konflikt) head.append(el("span", "nflag", "⚠ Krisenzone"));
    body.append(head);
    body.append(el("div", "nt", n.titel));
    if (n.info) body.append(el("div", "ninfo", n.info));
    row.append(body);
    row.onclick = () => { if (n.verortet) { ckActive = i; ckFocusAt = performance.now() + 9000; setFocus(i); ckFocusShown = i; } highlightNews(); };
    ckSide.append(row);
  });
  highlightNews();
}
function highlightNews() {
  [...ckSide.querySelectorAll(".nitem")].forEach((r, i) => r.classList.toggle("active", i === ckActive));
}

// Seitenleiste Märkte: Top-Bewegungen + Wetter Südtirol
function renderMarktSide() {
  ckSide.className = "ck-side markt";
  ckSide.innerHTML = "";
  // Top-Bewegungen (stärkste Gewinner/Verlierer)
  ckSide.append(el("h5", "", "Top‑Bewegungen"));
  const mv = el("div", "mv-list");
  [...ckQuotes].filter((q) => q.preis > 0).sort((a, b) => Math.abs(b.prozent) - Math.abs(a.prozent)).slice(0, 6).forEach((q) => {
    const up = q.prozent >= 0.05, down = q.prozent <= -0.05;
    const r = el("div", "mv-row");
    r.append(el("span", "mv-name", q.label));
    const cur = CUR[q.waehrung] || q.waehrung || "";
    r.append(el("span", "mv-price", `${nfmt(q.preis)} ${cur}`.trim()));
    r.append(el("span", "mv-chg " + (up ? "up" : down ? "down" : "flat"),
      `${up ? "▲" : down ? "▼" : "="} ${q.prozent >= 0 ? "+" : ""}${q.prozent.toLocaleString("de-DE", { minimumFractionDigits: 2, maximumFractionDigits: 2 })} %`));
    mv.append(r);
  });
  ckSide.append(mv);
}

// Wetter-Ansicht im Welt-Netz (Globus zoomt nach Südtirol) – von Nova per Sprache ausgelöst
// Wetter direkt auf der Karte: schwebendes Glas-Panel über dem gezoomten Südtirol
function renderWetterMap() {
  const wx = $("#ck-wx");
  if (!wx) return;
  wx.innerHTML = "";
  if (!ckWetter) { wx.append(el("div", "wx-ort", "Wetter wird geladen …")); return; }
  wx.append(el("div", "wx-ort", (ckWetter.ort || "Südtirol")));
  const now = el("div", "wx-now");
  now.append(el("span", "wx-ico", WX_ICON(ckWetter.code)));
  now.append(el("span", "wx-temp", `${Math.round(ckWetter.temp)}°`));
  now.append(el("span", "wx-txt", ckWetter.text || ""));
  wx.append(now);
  const days = el("div", "wx-days");
  (ckWetter.tage || []).slice(0, 4).forEach((d, i) => {
    const c = el("div", "wx-day");
    c.append(el("span", "wx-dn", i === 0 ? "Heute" : WDAY(d.tag)));
    c.append(el("span", "wx-di", WX_ICON(d.code)));
    c.append(el("span", "wx-dt", `${Math.round(d.max)}° / ${Math.round(d.min)}°`));
    days.append(c);
  });
  wx.append(days);
}

const WX_ICON = (c) => c === 0 ? "☀️" : c <= 2 ? "🌤️" : c === 3 ? "☁️" : (c === 45 || c === 48) ? "🌫️" : (c >= 51 && c <= 67) ? "🌧️" : (c >= 71 && c <= 86) ? "🌨️" : (c >= 95) ? "⛈️" : "🌡️";
const WDAY = (iso) => { try { return new Date(iso).toLocaleDateString("de-DE", { weekday: "short" }); } catch { return ""; } };

// Markt-Raster: 6+ echte Intraday-Charts mit Preis- (links) und Zeitachse (unten)
function renderMarktGrid() {
  ckGrid.innerHTML = "";
  ckRaster.forEach((v) => {
    const card = el("div", "mc");
    const head = el("div", "mc-head");
    head.append(el("span", "mc-name", v.label));
    const up = v.prozent >= 0.05, down = v.prozent <= -0.05;
    const cur = CUR[v.waehrung] || v.waehrung || "";
    head.append(el("span", "mc-price", v.preis > 0 ? `${nfmt(v.preis)} ${cur}`.trim() : "–"));
    head.append(el("span", "mc-chg " + (up ? "up" : down ? "down" : "flat"),
      `${up ? "▲" : down ? "▼" : "="} ${v.prozent >= 0 ? "+" : ""}${v.prozent.toLocaleString("de-DE", { minimumFractionDigits: 2, maximumFractionDigits: 2 })} %`));
    card.append(head);
    const cv = el("canvas", "mc-chart");
    card.append(cv);
    ckGrid.append(card);
    requestAnimationFrame(() => drawMiniChart(cv, v));
  });
}

// Ein Intraday-Chart mit Achsen in eine Karte zeichnen
function drawMiniChart(cv, v) {
  const rect = cv.getBoundingClientRect();
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  cv.width = Math.max(1, Math.round(rect.width * dpr));
  cv.height = Math.max(1, Math.round(rect.height * dpr));
  const g = cv.getContext("2d");
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  const w = rect.width, h = rect.height;
  g.clearRect(0, 0, w, h);
  const pts = v.punkte || [];
  const padL = 52, padB = 18, padT = 8, padR = 10;
  const x0 = padL, x1 = w - padR, y0 = padT, y1 = h - padB;
  if (pts.length < 2) { g.fillStyle = "rgba(233,243,255,0.4)"; g.font = "12px system-ui"; g.fillText("Keine Daten", x0, (y0 + y1) / 2); return; }
  const lo = Math.min(...pts), hi = Math.max(...pts), span = hi - lo || 1;
  const vortag = v.vortag || pts[0];
  const up = pts[pts.length - 1] >= vortag;
  const col = up ? "#6bffb0" : "#ff6b84";
  const X = (i) => x0 + (i / (pts.length - 1)) * (x1 - x0);
  const Y = (val) => y1 - ((val - lo) / span) * (y1 - y0);
  // Preisachse links (3 Marken)
  g.strokeStyle = "rgba(127,232,255,0.08)"; g.lineWidth = 1;
  g.fillStyle = "rgba(233,243,255,0.5)"; g.font = "10px system-ui"; g.textBaseline = "middle";
  for (let i = 0; i <= 2; i++) {
    const val = lo + (span * i) / 2, y = Y(val);
    g.beginPath(); g.moveTo(x0, y); g.lineTo(x1, y); g.stroke();
    g.fillText(nfmt(val), 4, y);
  }
  // Vortagslinie
  if (v.vortag) { g.setLineDash([3, 5]); g.strokeStyle = "rgba(233,243,255,0.22)"; g.beginPath(); g.moveTo(x0, Y(vortag)); g.lineTo(x1, Y(vortag)); g.stroke(); g.setLineDash([]); }
  // Fläche + Linie
  const grad = g.createLinearGradient(0, y0, 0, y1);
  grad.addColorStop(0, col + "33"); grad.addColorStop(1, col + "00");
  g.beginPath(); g.moveTo(X(0), Y(pts[0]));
  for (let i = 1; i < pts.length; i++) g.lineTo(X(i), Y(pts[i]));
  g.lineTo(X(pts.length - 1), y1); g.lineTo(X(0), y1); g.closePath(); g.fillStyle = grad; g.fill();
  g.beginPath(); g.moveTo(X(0), Y(pts[0]));
  for (let i = 1; i < pts.length; i++) g.lineTo(X(i), Y(pts[i]));
  g.strokeStyle = col; g.lineWidth = 1.8; g.lineJoin = "round"; g.stroke();
  // Endpunkt
  g.beginPath(); g.arc(X(pts.length - 1), Y(pts[pts.length - 1]), 2.6, 0, 7); g.fillStyle = col; g.fill();
  // Zeitachse unten (Start–Ende aus echten Zeitstempeln)
  g.fillStyle = "rgba(233,243,255,0.45)"; g.textBaseline = "alphabetic";
  const zt = v.zeiten || [];
  const lab = (u) => { try { return new Date(u * 1000).toLocaleTimeString("de-DE", { hour: "2-digit", minute: "2-digit" }); } catch { return ""; } };
  if (zt.length) {
    g.textAlign = "left"; g.fillText(lab(zt[0]), x0, h - 5);
    g.textAlign = "center"; g.fillText(lab(zt[Math.floor(zt.length / 2)]), (x0 + x1) / 2, h - 5);
    g.textAlign = "right"; g.fillText(lab(zt[zt.length - 1]), x1, h - 5);
    g.textAlign = "left";
  }
}

// --- Globus-Mathematik (orthografische Projektion) ---
function latlon3(lat, lon) {
  const a = lat * Math.PI / 180, b = lon * Math.PI / 180;
  return { x: Math.cos(a) * Math.sin(b), y: Math.sin(a), z: Math.cos(a) * Math.cos(b) };
}
function rotY(p, r) { return { x: p.x * Math.cos(r) + p.z * Math.sin(r), y: p.y, z: -p.x * Math.sin(r) + p.z * Math.cos(r) }; }
function rotX(p, r) { return { x: p.x, y: p.y * Math.cos(r) - p.z * Math.sin(r), z: p.y * Math.sin(r) + p.z * Math.cos(r) }; }
function rotZ(p, r) { return { x: p.x * Math.cos(r) - p.y * Math.sin(r), y: p.x * Math.sin(r) + p.y * Math.cos(r), z: p.z }; }
const CK_ROLL = -0.22;            // diagonale Neigung
const CK_FIX_ROT = -12 * Math.PI / 180;  // feste Ausrichtung: Europa/Afrika vorne
const CK_FIX_TILT = 0.5;          // feste Kippung (Nordhalbkugel leicht nach vorn)
let ckFocusAt = 0;                // wann als Nächstes der Brennpunkt (nur Label/Marker) wechselt
let ckZoom = 1;                   // sanfter Zoom in den aktiven Kontinent
let ckWeatherMode = false;        // Welt-Netz zeigt Wetter (zoomt nach Südtirol)
const SUEDTIROL = { lat: 46.5, lon: 11.35, region: "Südtirol" };

function ckLoop() {
  ckRAF = requestAnimationFrame(ckLoop);
  const w = ckCanvas._w || 1, h = ckCanvas._h || 1;
  ckCtx.clearRect(0, 0, w, h);
  if (ckMode === "welt") drawGlobe(w, h); else drawMarket(w, h);
}

let ckGlobeNext = 0, ckFocusShown = -2;
const bezier = (p0, c, p1, t) => {
  const u = 1 - t;
  return { x: u * u * p0.x + 2 * u * t * c.x + t * t * p1.x, y: u * u * p0.y + 2 * u * t * c.y + t * t * p1.y };
};

function setFocus(i) {
  const f = $("#ck-focus");
  const n = ckNews[i];
  if (!n || !n.verortet) { f.classList.remove("show"); return; }
  f.innerHTML = "";
  f.append(el("div", "cf-kicker", "◢ Brennpunkt"));
  f.append(el("div", "cf-region", (n.region || "").toUpperCase()));
  f.append(el("div", "cf-title", n.titel));
  f.classList.add("show");
}

function drawGlobe(w, h) {
  const cx = w * 0.48, cy = h * 0.5, R = Math.min(w, h) * 0.80;
  const now = performance.now(), ts = now / 1000;
  const geo = ckWeatherMode ? [] : ckNews.map((n, i) => ({ n, i })).filter((o) => o.n.verortet);
  // Globus steht FEST – nur der Brennpunkt (Label + Marker) wechselt, die Kugel dreht sich nicht.
  if (!ckWeatherMode && geo.length) {
    if (ckActive < 0 || now > ckFocusAt) {
      ckFocusAt = now + 5000;
      const cur = geo.findIndex((o) => o.i === ckActive);
      ckActive = geo[(cur + 1) % geo.length].i; highlightNews();
    }
  }
  if (!ckWeatherMode && ckActive !== ckFocusShown) { setFocus(ckActive); ckFocusShown = ckActive; }
  // feste Ausrichtung + Diagonale
  const proj = (p) => ({ x: cx + p.x * R, y: cy - p.y * R, front: p.z > 0 });
  const pt = (lat, lon) => proj(rotZ(rotX(rotY(latlon3(lat, lon), CK_FIX_ROT), CK_FIX_TILT), CK_ROLL));

  // Zoom in den aktiven Kontinent (Wetter → Südtirol): sanft rein, halten, wieder raus
  const fN = ckWeatherMode ? SUEDTIROL : (ckNews[ckActive] && ckNews[ckActive].verortet ? ckNews[ckActive] : null);
  const fP = fN ? pt(fN.lat, fN.lon) : null;
  let zTarget = 1;
  if (fP && fP.front) {
    if (ckWeatherMode) zTarget = 2.3;
    else {
      const into = (now - (ckFocusAt - 5000)) / 5000; // 0..1 im Brennpunkt-Fenster
      zTarget = into < 0.72 ? 1.7 : 1.0;               // reinzoomen, kurz vor Wechsel wieder raus
    }
  }
  ckZoom += (zTarget - ckZoom) * (ckWeatherMode ? 0.1 : 0.04);
  const zc = fP && fP.front ? fP : { x: cx, y: cy };
  ckCtx.save();
  if (ckZoom > 1.01) { ckCtx.translate(zc.x, zc.y); ckCtx.scale(ckZoom, ckZoom); ckCtx.translate(-zc.x, -zc.y); }

  // Atmosphäre: warmer Außen-Schein + zarter Rand
  const halo = ckCtx.createRadialGradient(cx, cy, R * 0.9, cx, cy, R * 1.22);
  halo.addColorStop(0, "rgba(255,176,112,0.10)"); halo.addColorStop(0.55, "rgba(127,232,255,0.06)"); halo.addColorStop(1, "rgba(127,232,255,0)");
  ckCtx.beginPath(); ckCtx.arc(cx, cy, R * 1.22, 0, 7); ckCtx.fillStyle = halo; ckCtx.fill();

  ckCtx.save();
  ckCtx.beginPath(); ckCtx.arc(cx, cy, R, 0, 7); ckCtx.clip();
  // Ozean mit Licht von oben links
  const oc = ckCtx.createRadialGradient(cx - R * 0.35, cy - R * 0.4, R * 0.15, cx, cy, R * 1.05);
  oc.addColorStop(0, "rgba(22,48,70,1)"); oc.addColorStop(0.6, "rgba(9,22,36,1)"); oc.addColorStop(1, "rgba(3,8,14,1)");
  ckCtx.beginPath(); ckCtx.arc(cx, cy, R, 0, 7); ckCtx.fillStyle = oc; ckCtx.fill();
  // Kontinente: echt EXTRUDIERT – sie stehen als 3D-Platten aus der Kugel heraus
  if (window.WORLD) {
    ckCtx.lineJoin = "round";
    const EX = 7; // Höhe der Extrusion in px (nach oben-links = zum Licht)
    const path = (run) => { ckCtx.beginPath(); ckCtx.moveTo(run[0].x, run[0].y); for (let k = 1; k < run.length; k++) ckCtx.lineTo(run[k].x, run[k].y); ckCtx.closePath(); };
    for (const ring of window.WORLD) {
      let run = [];
      const flush = () => {
        if (run.length >= 2) {
          // 1) Schlagschatten der angehobenen Platte (unten-rechts)
          ckCtx.save(); ckCtx.shadowColor = "rgba(0,0,0,0.55)"; ckCtx.shadowBlur = 10; ckCtx.shadowOffsetX = 4; ckCtx.shadowOffsetY = 6;
          path(run); ckCtx.fillStyle = "rgba(10,20,32,0.9)"; ckCtx.fill(); ckCtx.restore();
          // 2) Seitenwände: dunkle Flächen zwischen Boden (run) und angehobener Deckfläche (run - EX nach oben-links)
          const top = run.map((p) => ({ x: p.x - EX * 0.5, y: p.y - EX }));
          ckCtx.fillStyle = "rgba(26,46,64,0.95)";
          for (let k = 0; k < run.length - 1; k++) {
            ckCtx.beginPath();
            ckCtx.moveTo(run[k].x, run[k].y); ckCtx.lineTo(run[k + 1].x, run[k + 1].y);
            ckCtx.lineTo(top[k + 1].x, top[k + 1].y); ckCtx.lineTo(top[k].x, top[k].y);
            ckCtx.closePath(); ckCtx.fill();
          }
          // 3) Deckfläche oben (heller) + Ränder
          ckCtx.beginPath(); ckCtx.moveTo(top[0].x, top[0].y);
          for (let k = 1; k < top.length; k++) ckCtx.lineTo(top[k].x, top[k].y);
          ckCtx.closePath();
          ckCtx.fillStyle = "rgba(74,114,142,0.95)"; ckCtx.fill();
          ckCtx.strokeStyle = "rgba(10,20,32,0.7)"; ckCtx.lineWidth = 2; ckCtx.stroke();          // tiefer Rand
          ckCtx.strokeStyle = "rgba(205,240,255,0.85)"; ckCtx.lineWidth = 1.1; ckCtx.stroke();     // Lichtgrat
        }
        run = [];
      };
      for (let k = 0; k < ring.length; k += 2) {
        const p = pt(ring[k + 1], ring[k]);
        if (p.front) run.push(p); else flush();
      }
      flush();
    }
  }
  // zartes Gitternetz über allem
  ckCtx.lineWidth = 1;
  for (let lat = -60; lat <= 60; lat += 30) {
    ckCtx.beginPath(); let s = false;
    for (let lon = 0; lon <= 360; lon += 5) { const p = pt(lat, lon); if (p.front) { s ? ckCtx.lineTo(p.x, p.y) : (ckCtx.moveTo(p.x, p.y), s = true); } else s = false; }
    ckCtx.strokeStyle = "rgba(127,232,255,0.07)"; ckCtx.stroke();
  }
  for (let lon = 0; lon < 360; lon += 30) {
    ckCtx.beginPath(); let s = false;
    for (let lat = -90; lat <= 90; lat += 5) { const p = pt(lat, lon); if (p.front) { s ? ckCtx.lineTo(p.x, p.y) : (ckCtx.moveTo(p.x, p.y), s = true); } else s = false; }
    ckCtx.strokeStyle = "rgba(127,232,255,0.06)"; ckCtx.stroke();
  }
  // 3D-Volumen: Kugel-Schattierung (Licht oben links, Terminator unten rechts)
  const shade = ckCtx.createRadialGradient(cx - R * 0.4, cy - R * 0.45, R * 0.1, cx + R * 0.25, cy + R * 0.3, R * 1.25);
  shade.addColorStop(0, "rgba(255,255,255,0.22)");
  shade.addColorStop(0.42, "rgba(255,255,255,0)");
  shade.addColorStop(0.7, "rgba(0,0,0,0.18)");
  shade.addColorStop(1, "rgba(0,0,0,0.5)");
  ckCtx.save(); ckCtx.globalCompositeOperation = "soft-light";
  ckCtx.beginPath(); ckCtx.arc(cx, cy, R, 0, 7); ckCtx.fillStyle = shade; ckCtx.fill();
  ckCtx.restore();
  // Glanzlicht oben links (Specular) für den plastischen Ball-Look
  const spec = ckCtx.createRadialGradient(cx - R * 0.42, cy - R * 0.46, 0, cx - R * 0.42, cy - R * 0.46, R * 0.7);
  spec.addColorStop(0, "rgba(190,240,255,0.14)"); spec.addColorStop(1, "rgba(190,240,255,0)");
  ckCtx.beginPath(); ckCtx.arc(cx, cy, R, 0, 7); ckCtx.fillStyle = spec; ckCtx.fill();
  ckCtx.restore();
  // Rand-Glühen
  ckCtx.beginPath(); ckCtx.arc(cx, cy, R, 0, 7); ckCtx.strokeStyle = "rgba(127,232,255,0.45)"; ckCtx.lineWidth = 1.4; ckCtx.stroke();

  // Echte Reise-Linien: sie ZEICHNEN sich vom Brennpunkt zu jedem anderen Punkt (wachsen, halten, verblassen)
  const aN = ckNews[ckActive];
  const aP = aN && aN.verortet ? pt(aN.lat, aN.lon) : null;
  if (aP && aP.front) {
    const others = geo.filter((o) => o.i !== ckActive).map((o) => ({ o, p: pt(o.n.lat, o.n.lon) })).filter((e) => e.p.front);
    others.forEach((e, gi) => {
      const p = e.p;
      const c = { x: (p.x + aP.x) / 2, y: (p.y + aP.y) / 2 - R * 0.26 };
      // Fortschritt pro Linie: 0→1 zeichnen (0,65 s), halten, dann verblassen – versetzt je Linie
      const cyc = 2.8, local = ((ts + gi * 0.45) % cyc) / cyc;
      const draw = Math.min(1, local / 0.42);
      const alpha = local < 0.5 ? 1 : Math.max(0, 1 - (local - 0.5) / 0.5);
      if (alpha <= 0.02) return;
      const steps = Math.max(2, Math.round(26 * draw));
      const kon = e.o.n.konflikt;
      const base = kon ? "230,110,85" : "225,185,110";
      // weicher, MATTER Schein (leuchtet, glänzt aber nicht)
      ckCtx.beginPath();
      for (let s = 0; s <= steps; s++) { const b = bezier(p, c, aP, (s / steps) * draw); s ? ckCtx.lineTo(b.x, b.y) : ckCtx.moveTo(b.x, b.y); }
      ckCtx.strokeStyle = `rgba(${base},${0.1 * alpha})`; ckCtx.lineWidth = 7; ckCtx.lineCap = "round"; ckCtx.lineJoin = "round"; ckCtx.stroke();
      // Linie selbst
      ckCtx.beginPath();
      for (let s = 0; s <= steps; s++) { const b = bezier(p, c, aP, (s / steps) * draw); s ? ckCtx.lineTo(b.x, b.y) : ckCtx.moveTo(b.x, b.y); }
      ckCtx.strokeStyle = `rgba(${base},${0.6 * alpha})`; ckCtx.lineWidth = 2.6; ckCtx.stroke();
      // dezenter Kopf (kein greller Punkt)
      const tip = bezier(p, c, aP, draw);
      ckCtx.beginPath(); ckCtx.arc(tip.x, tip.y, 2.4, 0, 7); ckCtx.fillStyle = `rgba(${base},${0.8 * alpha})`; ckCtx.fill();
    });
  }
  // Marker: kleine 3D-Edelstein-/Pin-Markierung (keine leuchtenden Punkte), matt
  geo.forEach((o) => {
    const p = pt(o.n.lat, o.n.lon);
    if (!p.front) return;
    const active = o.i === ckActive;
    const kon = o.n.konflikt;
    const pulse = active ? 1 + 0.06 * Math.sin(ts * 3 + o.i) : 1;
    const hgt = (kon ? 15 : active ? 16 : 11) * pulse, wdt = (active ? 6 : 4.6);
    const lit = kon ? "#ff8a68" : active ? "#ffd36b" : "#f0b067";   // beleuchtete Seite
    const drk = kon ? "#b84a34" : active ? "#b88528" : "#9a6a34";   // Schattenseite
    const apX = p.x, apY = p.y - hgt;        // Spitze oben
    const mY = p.y - hgt * 0.52;             // Mitte (breiteste Stelle)
    // Fußschatten auf der Oberfläche
    ckCtx.beginPath(); ckCtx.ellipse(p.x, p.y, wdt * 0.9, 2.2, 0, 0, 7); ckCtx.fillStyle = "rgba(0,0,0,0.4)"; ckCtx.fill();
    // linke (helle) Facette
    ckCtx.beginPath(); ckCtx.moveTo(apX, apY); ckCtx.lineTo(p.x - wdt, mY); ckCtx.lineTo(p.x, p.y); ckCtx.closePath();
    ckCtx.fillStyle = lit; ckCtx.fill();
    // rechte (dunkle) Facette
    ckCtx.beginPath(); ckCtx.moveTo(apX, apY); ckCtx.lineTo(p.x + wdt, mY); ckCtx.lineTo(p.x, p.y); ckCtx.closePath();
    ckCtx.fillStyle = drk; ckCtx.fill();
    // Kante
    ckCtx.beginPath(); ckCtx.moveTo(apX, apY); ckCtx.lineTo(p.x, p.y); ckCtx.strokeStyle = "rgba(255,255,255,0.25)"; ckCtx.lineWidth = 0.8; ckCtx.stroke();
    // matter Puls-Ring am Fuß beim aktiven / bei Krisenzonen (dezent)
    if (active || kon) {
      const rr = 5 + ((ts * (kon ? 20 : 15)) % (kon ? 24 : 20));
      ckCtx.beginPath(); ckCtx.ellipse(p.x, p.y, rr, rr * 0.4, 0, 0, 7);
      ckCtx.strokeStyle = (kon ? "rgba(255,120,90," : "rgba(255,205,110,") + Math.max(0, 0.42 - rr / 60) + ")"; ckCtx.lineWidth = 1.4; ckCtx.stroke();
    }
  });
  // Wetter: ein Pin direkt auf Südtirol setzen (keine News-Marker in diesem Modus)
  if (ckWeatherMode) {
    const p = pt(SUEDTIROL.lat, SUEDTIROL.lon);
    if (p.front) {
      const ts2 = ts, hgt = 18 + 0.8 * Math.sin(ts2 * 3), wdt = 6;
      const apX = p.x, apY = p.y - hgt, mY = p.y - hgt * 0.52;
      ckCtx.beginPath(); ckCtx.ellipse(p.x, p.y, wdt * 0.9, 2.4, 0, 0, 7); ckCtx.fillStyle = "rgba(0,0,0,0.42)"; ckCtx.fill();
      ckCtx.beginPath(); ckCtx.moveTo(apX, apY); ckCtx.lineTo(p.x - wdt, mY); ckCtx.lineTo(p.x, p.y); ckCtx.closePath(); ckCtx.fillStyle = "#ffd36b"; ckCtx.fill();
      ckCtx.beginPath(); ckCtx.moveTo(apX, apY); ckCtx.lineTo(p.x + wdt, mY); ckCtx.lineTo(p.x, p.y); ckCtx.closePath(); ckCtx.fillStyle = "#b88528"; ckCtx.fill();
      const rr = 5 + ((ts2 * 15) % 20);
      ckCtx.beginPath(); ckCtx.ellipse(p.x, p.y, rr, rr * 0.4, 0, 0, 7);
      ckCtx.strokeStyle = "rgba(255,205,110," + Math.max(0, 0.42 - rr / 60) + ")"; ckCtx.lineWidth = 1.4; ckCtx.stroke();
    }
  }
  ckCtx.restore(); // Zoom-Transform beenden
}

function drawMarket(w, h) {
  // alle paar Sekunden den nächsten Wert zeigen
  const now = performance.now();
  if (now > ckCycleAt && ckQuotes.length) {
    ckCycleAt = now + 8000;
    if (ckActive >= 0) {} // (kein Auto-Wechsel bei manueller Wahl in dieser Sekunde)
    ckSel = (ckSel + 1) % ckQuotes.length;
    ckSeriesFor = ""; renderMarktSide(); loadSeries();
  }
  const pad = 46, x0 = pad, x1 = w - 396 - pad, y0 = 40, y1 = h - 54;  // rechts Platz für die Seitenleiste lassen
  const q = ckQuotes[ckSel];
  // Raster
  ckCtx.strokeStyle = "rgba(127,232,255,0.07)"; ckCtx.lineWidth = 1;
  for (let i = 0; i <= 4; i++) { const y = y0 + (y1 - y0) * i / 4; ckCtx.beginPath(); ckCtx.moveTo(x0, y); ckCtx.lineTo(x1, y); ckCtx.stroke(); }
  const pts = ckSeries && ckSeries.punkte && ckSeries.punkte.length > 1 ? ckSeries.punkte : null;
  if (pts) {
    const lo = Math.min(...pts), hi = Math.max(...pts), span = hi - lo || 1;
    const vortag = ckSeries.vortag || pts[0];
    const up = pts[pts.length - 1] >= vortag;
    const col = up ? "#6bffb0" : "#ff6b84";
    const X = (i) => x0 + (i / (pts.length - 1)) * (x1 - x0);
    const Y = (v) => y1 - ((v - lo) / span) * (y1 - y0);
    // Vortags-Linie
    if (ckSeries.vortag) {
      ckCtx.setLineDash([4, 6]); ckCtx.strokeStyle = "rgba(233,243,255,0.25)"; ckCtx.beginPath();
      ckCtx.moveTo(x0, Y(vortag)); ckCtx.lineTo(x1, Y(vortag)); ckCtx.stroke(); ckCtx.setLineDash([]);
    }
    // wie weit die Linie schon „gezeichnet“ ist (animiert von links nach rechts beim Wechsel)
    const prog = Math.min(1, (now - (ckCycleAt - 8000)) / 900);
    const nShow = Math.max(2, Math.floor(pts.length * (0.15 + 0.85 * prog)));
    // Fläche
    const grad = ckCtx.createLinearGradient(0, y0, 0, y1);
    grad.addColorStop(0, col + "33"); grad.addColorStop(1, col + "00");
    ckCtx.beginPath(); ckCtx.moveTo(X(0), Y(pts[0]));
    for (let i = 1; i < nShow; i++) ckCtx.lineTo(X(i), Y(pts[i]));
    ckCtx.lineTo(X(nShow - 1), y1); ckCtx.lineTo(X(0), y1); ckCtx.closePath(); ckCtx.fillStyle = grad; ckCtx.fill();
    // Linie
    ckCtx.beginPath(); ckCtx.moveTo(X(0), Y(pts[0]));
    for (let i = 1; i < nShow; i++) ckCtx.lineTo(X(i), Y(pts[i]));
    ckCtx.strokeStyle = col; ckCtx.lineWidth = 2; ckCtx.lineJoin = "round"; ckCtx.stroke();
    // laufender Punkt mit Glühen
    const ex = X(nShow - 1), ey = Y(pts[nShow - 1]);
    ckCtx.beginPath(); ckCtx.arc(ex, ey, 5 + Math.sin(now / 200) * 1.5, 0, 7); ckCtx.fillStyle = col + "33"; ckCtx.fill();
    ckCtx.beginPath(); ckCtx.arc(ex, ey, 3, 0, 7); ckCtx.fillStyle = col; ckCtx.fill();
  } else {
    ckCtx.fillStyle = "rgba(233,243,255,0.4)"; ckCtx.font = "14px Segoe UI, sans-serif"; ckCtx.textAlign = "center";
    ckCtx.fillText("Lade Tagesverlauf …", w / 2, (y0 + y1) / 2); ckCtx.textAlign = "left";
  }
  // Kopf: Name + großer Kurs
  if (q) {
    const cur = CUR[q.waehrung] || q.waehrung || "";
    ckCtx.fillStyle = "#e9f3ff"; ckCtx.font = "600 22px Segoe UI, sans-serif"; ckCtx.fillText(q.label, x0, y0 - 12);
    ckCtx.textAlign = "right";
    ckCtx.font = "600 24px Segoe UI, sans-serif"; ckCtx.fillStyle = "#e9f3ff";
    ckCtx.fillText(q.preis > 0 ? `${nfmt(q.preis)} ${cur}`.trim() : "–", x1, y0 - 12);
    const up = q.prozent >= 0.05, down = q.prozent <= -0.05;
    ckCtx.font = "600 14px Segoe UI, sans-serif"; ckCtx.fillStyle = up ? "#6bffb0" : down ? "#ff6b84" : "rgba(233,243,255,0.5)";
    ckCtx.fillText(`${up ? "▲" : down ? "▼" : "="} ${q.prozent >= 0 ? "+" : ""}${q.prozent.toLocaleString("de-DE", { minimumFractionDigits: 2, maximumFractionDigits: 2 })} %`, x1, y1 + 36);
    ckCtx.textAlign = "left";
  }
}

// ---------------------------------------------------------------------------
// Stimme
// ---------------------------------------------------------------------------
let audioCtx = null;
function ensureAudioCtx() {
  if (!audioCtx) audioCtx = new (window.AudioContext || window.webkitAudioContext)();
  if (audioCtx.state === "suspended") audioCtx.resume();
  return audioCtx;
}

// ElevenLabs zuerst; sind die Credits leer (oder klappt es nicht), spricht Nova mit der besten kostenlosen Stimme
// und versucht ElevenLabs erst später wieder (Credits leer: in 6 Stunden, sonst in 2 Minuten).
let elevenPauseUntil = 0;
try { localStorage.removeItem("nova-eleven-pause"); } catch {}

// Reihenfolge macht der Kern: ElevenLabs -> Azure (gratis) -> Piper auf dem PC. Nur wenn alles scheitert: Windows-Stimme.
// Kurze Sofort-Antworten, schon vorab vertont (kommen ohne Wartezeit)
const FILLERS_ASK = ["Moment, ich schau kurz nach.", "Sekunde, ich schau nach.", "Gute Frage, Moment."];
const FILLERS_DO = ["Mach ich, Sekunde.", "Okay, einen Moment.", "Bin dran."];
const fillerCache = {};
async function preloadFillers() {
  const engine = settings?.voice_engine || "";
  for (const t of [...FILLERS_ASK, ...FILLERS_DO]) {
    const key = `${engine}|${t}`;
    if (fillerCache[key]) continue;
    try { fillerCache[key] = await invoke("speak", { text: t, vorrat: true }); } catch { return; }
  }
}
async function sayFiller(text) {
  if (novaWhere === "handy") return;
  const ask = /\?\s*$|^(wer|was|wie|wo|wann|warum|wieso|weshalb|welche[rsnm]?|kannst|gibt|ist|hast|weißt|sag mir)\b/i.test(text.trim());
  const list = ask ? FILLERS_ASK : FILLERS_DO;
  const t = list[Math.floor(Math.random() * list.length)];
  caption("nova", t);
  const a = fillerCache[`${settings?.voice_engine || ""}|${t}`];
  // Ohne vorab vertonten Ton nur anzeigen: spart das Gratis-Kontingent der Stimme für die echte Antwort
  if (a) await playMp3(a.b64, a.mime);
}

// Satz-für-Satz-Streaming: Nova schickt jeden fertigen Satz sofort (Event "nova-sprich"), wir vertonen und
// spielen ihn nacheinander ab, während der Rest der Antwort noch entsteht. Das bringt die „6 Sek → 1 Sek".
const SPRICH_ENDE = "\u0000";
const streamPlayer = {
  active: false,     // nur beim lokalen Vordergrund-Zug an (vom Mikro/Textfeld)
  sawAny: false,     // mindestens ein Satz kam an
  tail: Promise.resolve(), // Abspiel-Kette (ein Satz nach dem anderen)
  onFirst: null,     // beim ersten Satz aufrufen (z. B. Füllsatz abbrechen)
  endP: Promise.resolve(),
  endResolve: null,
};
function resetStreamPlayer() {
  streamPlayer.active = true;
  streamPlayer.sawAny = false;
  streamPlayer.tail = Promise.resolve();
  streamPlayer.onFirst = null;
  streamPlayer.endP = new Promise((r) => (streamPlayer.endResolve = r));
}
async function speakOne(text) {
  try {
    const a = await invoke("speak", { text });
    await playMp3(a.b64, a.mime);
  } catch (e) {
    if (!warnedVoice) { toast(`Stimme: ${e}`, 10000); warnedVoice = true; }
    await speakWindows(text);
  }
}
function streamSay(payload) {
  if (!streamPlayer.active) return;        // Ereignisse außerhalb eines lokalen Zugs ignorieren
  if (payload === SPRICH_ENDE) { streamPlayer.endResolve && streamPlayer.endResolve(); return; }
  if (novaWhere === "handy") return;       // auf dem Handy schweigt der PC
  const text = (payload || "").trim();
  if (!text) return;
  if (/^\(?\s*still\s*\)?\.?$/i.test(text)) return;  // „(still)“ nie vorlesen
  if (!streamPlayer.sawAny) {
    streamPlayer.sawAny = true;
    setState("speaking");
    if (streamPlayer.onFirst) { try { streamPlayer.onFirst(); } catch {} }
  }
  streamPlayer.tail = streamPlayer.tail.then(() => speakOne(text));
}
listen("nova-sprich", (e) => streamSay(e.payload));

async function say(text) {
  if (novaWhere === "handy") return; // auf dem Handy: der PC schweigt ganz
  setState("speaking");
  // Schneller anfangen: der erste Satz wird zuerst vertont, der Rest gleichzeitig im Hintergrund
  const parts = splitFirstSentence(text);
  const jobs = parts.map((p) => invoke("speak", { text: p }).then((a) => ({ a }), (e) => ({ e, p })));
  for (const job of jobs) {
    const r = await job;
    if (r.a) {
      await playMp3(r.a.b64, r.a.mime);
    } else {
      if (!warnedVoice) {
        toast(`Stimme: ${r.e}`, 10000);
        warnedVoice = true;
      }
      await speakWindows(r.p);
    }
  }
  showVoiceProblem();
  setState("idle");
}

function splitFirstSentence(text) {
  if (text.length < 140) return [text];
  const m = text.match(/^(.{20,220}?[.!?…])\s+(.+)$/s);
  return m ? [m[1], m[2]] : [text];
}

function fakeLevel() {
  return setInterval(() => (level = 0.25 + Math.random() * 0.5), 90);
}

function playMp3(b64, mime = "audio/mpeg") {
  return new Promise((resolve) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const url = URL.createObjectURL(new Blob([bytes], { type: mime }));
    const audio = new Audio(url);
    const ac = ensureAudioCtx();
    let pulse = null, alive = true;
    const done = () => { alive = false; clearInterval(pulse); level = 0; spectrum = null; URL.revokeObjectURL(url); resolve(); };
    audio.onended = done;
    audio.onerror = done;
    if (ac.state !== "running") {
      pulse = fakeLevel();
      audio.play().catch(done);
      return;
    }
    const an = ac.createAnalyser();
    an.fftSize = 512;
    ac.createMediaElementSource(audio).connect(an);
    an.connect(ac.destination);
    const buf = new Uint8Array(an.fftSize);
    const freq = new Uint8Array(an.frequencyBinCount);
    const meter = () => {
      if (!alive) { spectrum = null; return; }
      an.getByteFrequencyData(freq);
      spectrum = freq;
      an.getByteTimeDomainData(buf);
      let sum = 0;
      for (const v of buf) sum += ((v - 128) / 128) ** 2;
      level = Math.min(1, Math.sqrt(sum / buf.length) * 4);
      requestAnimationFrame(meter);
    };
    audio.play().then(meter).catch(done);
  });
}

// Beste kostenlose deutsche Stimme: neuronale („Natural“/„Online“) vor den alten Windows-Stimmen, männlich bevorzugt.
function bestVoice() {
  const de = speechSynthesis.getVoices().filter((v) => v.lang && v.lang.toLowerCase().startsWith("de"));
  const score = (v) => {
    const n = v.name.toLowerCase();
    let s = 0;
    if (n.includes("natural")) s += 10;
    if (n.includes("online")) s += 4;
    if (/(conrad|florian|killian|ralf|stefan)/.test(n)) s += 3;
    if (v.lang.toLowerCase() === "de-de") s += 1;
    return s;
  };
  return de.sort((a, b) => score(b) - score(a))[0];
}
if ("speechSynthesis" in window) speechSynthesis.getVoices();

/** Kostenlose Stimme: erst Piper auf dem PC (klingt natürlich), nur wenn das (noch) nicht geht die Windows-Stimme. */
async function speakFallback(text) {
  try {
    const a = await invoke("speak", { text, freeOnly: true });
    return await playMp3(a.b64, a.mime);
  } catch {
    return speakWindows(text);
  }
}

function speakWindows(text) {
  return new Promise((resolve) => {
    if (!("speechSynthesis" in window)) return resolve();
    const u = new SpeechSynthesisUtterance(text);
    u.lang = "de-DE";
    const voice = bestVoice();
    if (voice) u.voice = voice;
    u.rate = 1.05;
    const pulse = fakeLevel();
    u.onend = u.onerror = () => { clearInterval(pulse); level = 0; resolve(); };
    speechSynthesis.speak(u);
  });
}

// ---------------------------------------------------------------------------
// Mikrofon: Aufnahme endet automatisch bei Stille
// ---------------------------------------------------------------------------
let micStream = null, micAnalyser = null, micBuf = null;
let noiseFloor = 0.01;

async function initMic() {
  if (micStream) return true;
  try {
    micStream = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    });
  } catch {
    toast("Kein Zugriff aufs Mikrofon. Prüf die Windows-Datenschutzeinstellungen.", 8000);
    return false;
  }
  const ac = ensureAudioCtx();
  micAnalyser = ac.createAnalyser();
  micAnalyser.fftSize = 1024;
  ac.createMediaStreamSource(micStream).connect(micAnalyser);
  micBuf = new Uint8Array(micAnalyser.fftSize);
  return true;
}

/** Mikrofon ganz freigeben (Windows zeigt es dann auch nicht mehr als benutzt an). */
function releaseMic() {
  if (!micStream) return;
  for (const t of micStream.getTracks()) t.stop();
  micStream = null;
  micAnalyser = null;
}

// ---------------------------------------------------------------------------
// Stimmabdruck: Aufnahme -> 16 kHz Mono-PCM (für die Stimm-Erkennung im Kern)
// ---------------------------------------------------------------------------
async function blobToPcm16(blob) {
  const ac = ensureAudioCtx();
  const decoded = await ac.decodeAudioData(await blob.arrayBuffer());
  const len = Math.ceil(decoded.duration * 16000);
  if (!len) return "";
  const off = new OfflineAudioContext(1, len, 16000);
  const src = off.createBufferSource();
  src.buffer = decoded;
  src.connect(off.destination);
  src.start();
  const data = (await off.startRendering()).getChannelData(0);
  const bytes = new Uint8Array(data.length * 2);
  const view = new DataView(bytes.buffer);
  for (let i = 0; i < data.length; i++) view.setInt16(i * 2, Math.max(-1, Math.min(1, data[i])) * 32767, true);
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}

/** Wer spricht? {wer: "ich" | "gast" | "fremd", name}. Im Zweifel er selbst (Stimmschloss aus, Prüfung klappt nicht). */
const ME = { wer: "ich" };
async function whoSpeaks(blob) {
  if (!settings || !settings.voice_lock) return ME;
  try {
    const r = await invoke("voice_check", { pcmB64: await blobToPcm16(blob) });
    return r && r.wer ? r : ME;
  } catch {
    return ME;
  }
}

let snapFreq = null, snapArmed = true, lastSnapT = 0;
// Merkmale eines Fingerschnippens: kurzer, lauter, sehr breitbandiger Knall (viel Höhen) – anders als Sprache.
function snapFeatures() {
  micAnalyser.getByteTimeDomainData(micBuf);
  let peak = 0;
  for (const v of micBuf) { const a = Math.abs((v - 128) / 128); if (a > peak) peak = a; }
  if (!snapFreq) snapFreq = new Uint8Array(micAnalyser.frequencyBinCount);
  micAnalyser.getByteFrequencyData(snapFreq);
  let hi = 0, all = 0;
  const cut = Math.floor(snapFreq.length * 0.38); // grob oberhalb ~4,5 kHz
  for (let i = 0; i < snapFreq.length; i++) { all += snapFreq[i]; if (i >= cut) hi += snapFreq[i]; }
  return { peak, hf: all > 0 ? hi / all : 0 };
}
// Ein zweites Schnippen 0,11–0,9 s nach dem ersten. Gibt true zurück, wenn das Paar gerade voll ist.
function snapHeard() {
  const { peak, hf } = snapFeatures();
  const loud = peak > Math.max(0.14, noiseFloor * 12) && hf > 0.42;
  const now = performance.now();
  if (loud && snapArmed) {
    snapArmed = false;
    if (lastSnapT && now - lastSnapT > 110 && now - lastSnapT < 900) { lastSnapT = 0; return true; }
    lastSnapT = now;
  } else if (!loud && peak < Math.max(0.08, noiseFloor * 5)) {
    snapArmed = true;
  }
  return false;
}

let micFreq = null;
function micLevel() {
  if (!micFreq) micFreq = new Uint8Array(micAnalyser.frequencyBinCount);
  if (state === "listening" || hearing) { micAnalyser.getByteFrequencyData(micFreq); spectrum = micFreq; }
  micAnalyser.getByteTimeDomainData(micBuf);
  let sum = 0;
  for (const v of micBuf) sum += ((v - 128) / 128) ** 2;
  return Math.sqrt(sum / micBuf.length);
}

const SNAP = { snap: true };
async function recordUtterance({ waitForSpeech = 6000, maxMs = 60000, silenceMs = 1100, cancel = () => false, detectSnap = false } = {}) {
  const threshold = () => Math.max(0.025, noiseFloor * 3);
  const snap = detectSnap && settings && settings.snap_wake;
  const startWait = performance.now();
  while (true) {
    if (cancel()) return null;
    if (snap && snapHeard()) return SNAP;
    const l = micLevel();
    if (state === "listening" || hearing) level = Math.min(1, l * 6);
    if (l > threshold()) break;
    noiseFloor = noiseFloor * 0.98 + l * 0.02;
    if (performance.now() - startWait > waitForSpeech) return null;
    await sleep(snap ? 20 : 40);
  }
  const mime = MediaRecorder.isTypeSupported("audio/webm;codecs=opus") ? "audio/webm;codecs=opus" : "audio/webm";
  setPhase("hoert");
  const rec = new MediaRecorder(micStream, { mimeType: mime });
  const chunks = [];
  rec.ondataavailable = (e) => e.data.size && chunks.push(e.data);
  const stopped = new Promise((r) => (rec.onstop = r));
  rec.start(250);
  const t0 = performance.now();
  let lastLoud = t0;
  while (performance.now() - t0 < maxMs && !cancel()) {
    const l = micLevel();
    level = Math.min(1, l * 6);
    edgeLevel(level);
    if (l > threshold() * 0.7) lastLoud = performance.now();
    if (performance.now() - lastLoud > silenceMs) break;
    await sleep(40);
  }
  rec.stop();
  await stopped;
  level = 0;
  edgeLevel(0);
  spectrum = null;
  if (cancel() || lastLoud - t0 < 250) { setPhase(phaseFor(state)); return null; }
  setPhase("erkennt");
  return new Blob(chunks, { type: mime });
}

// ElevenLabs geht nicht (Schlüssel, Credits)? Einmal sagen, warum – Nova läuft mit dem kostenlosen Ersatz weiter.
let shownProblem = "";
async function showVoiceProblem() {
  const p = await invoke("voice_problem").catch(() => "");
  if (p && p !== shownProblem) {
    shownProblem = p;
    toast(`${p} Ich nutze solange die kostenlose Spracherkennung und Stimme.`, 15000);
  }
}

let lastBlob = null; // letzte Aufnahme (für den Tonfall)
async function blobToText(blob) {
  lastBlob = { blob, at: Date.now() };
  const buf = new Uint8Array(await blob.arrayBuffer());
  let bin = "";
  for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
  let pcmB64 = "";
  try { pcmB64 = await blobToPcm16(blob); } catch {}
  const text = await invoke("transcribe", { audioB64: btoa(bin), mime: blob.type.split(";")[0], pcmB64 });
  showVoiceProblem();
  return text;
}

let pttActive = false;
async function pushToTalk() {
  if (state !== "idle" || pttActive) { pttActive = false; return; }
  if (novaWhere === "handy") { toast("Nova ist gerade auf deinem Handy. Klick aufs Tray-Symbol oder sag am Handy „Nova switch PC“.", 6000); return; }
  if (!(await initMic())) return;
  pttActive = true;
  setState("listening");
  try {
    const blob = await recordUtterance({ waitForSpeech: 8000, cancel: () => !pttActive });
    pttActive = false;
    if (!blob) { setState("idle"); return; }
    setState("thinking");
    const text = await blobToText(blob);
    setState("idle");
    if (text) await send(text);
    else setPhase("nicht", 2500);
  } catch (e) {
    pttActive = false;
    setState("idle");
    setPhase("nicht", 2500);
    toast(`Spracherkennung: ${e}`, 8000);
  }
}

let alwaysLoop = false;
let earlier = null; // letzter Satz ohne Namen (falls er danach nur „Nova“ sagt)
/** Nach einer Antwort kurz weiter zuhören: Redet er weiter mit Nova (ohne Weckwort), geht das Gespräch weiter. */
async function followUp(lastReply, who = ME) {
  while (lastReply && settings && settings.listen_mode === "immer" && settings.follow_up !== false && novaWhere !== "handy") {
    const blob = await recordUtterance({
      waitForSpeech: 9000,
      cancel: () => state !== "idle" || novaWhere === "handy",
    });
    if (!blob) return;
    let [heard, now] = await Promise.all([blobToText(blob), whoSpeaks(blob)]);
    // Gerade mit ihm geredet und die Stimme liegt nur knapp daneben: das ist er (kurze Sätze klingen anders)
    if (who.wer === "ich" && now.wer === "fremd" && now.nah) now = ME;
    // Jemand anderes mischt sich ein: nur mit Weckwort weiter (sonst redet er wohl mit ihm, nicht mit Nova)
    const sameVoice = now.wer === who.wer && (now.name || "") === (who.name || "");
    const command = sameVoice
      ? await invoke("hear", { text: heard || "", followup: true, lastReply })
      : await invoke("hear", { text: heard || "", followup: false, lastReply: "" });
    if (!command) { setPhase(null); return; } // er redet mit jemand anderem
    who = now;
    lastReply = await send(command, who);
  }
}

// Zweimal geschnippt: wie das Weckwort. Kurz bestätigen, dann den Befehl aufnehmen (gilt als von ihm).
async function wakeBySnap() {
  caption("nova", "");
  await say("Ja?");
  setState("listening");
  const b = await recordUtterance({ waitForSpeech: 6000, cancel: () => novaWhere === "handy" });
  setState("idle");
  if (!b || b === SNAP) { setPhase(null); return; }
  const text = await blobToText(b).catch(() => "");
  if (text) await followUp(await send(text, ME), ME);
  else setPhase("nicht", 2000);
}

async function runAlwaysListening() {
  if (alwaysLoop) return;
  alwaysLoop = true;
  while (settings && settings.listen_mode === "immer") {
    if (novaWhere === "handy") { releaseMic(); await sleep(1000); continue; }
    if (state !== "idle") { await sleep(200); continue; }
    if (!(await initMic())) { await sleep(5000); continue; }
    try {
      const blob = await recordUtterance({
        waitForSpeech: Infinity,
        detectSnap: true,
        cancel: () => state !== "idle" || settings.listen_mode !== "immer" || novaWhere === "handy",
      });
      if (blob === SNAP) { await wakeBySnap(); continue; }
      if (!blob) continue;
      // Erkennen und Stimme prüfen gleichzeitig (spart Zeit)
      const [heard, who] = await Promise.all([
        blobToText(blob).catch((e) => { toast(`Spracherkennung: ${e}`, 8000); return ""; }),
        whoSpeaks(blob),
      ]);
      const mine = who.wer === "ich";
      if (!heard) { setPhase(null); continue; }
      if ((await invoke("check_wake", { text: heard })) == null) {
        // Ohne Namen: merken. Sagt er gleich danach nur „Nova“, war das hier sein Auftrag (nichts geht verloren).
        if (mine) earlier = { text: heard, at: Date.now() };
        setPhase(null);
        continue;
      }
      // Redet er mit Nova oder nur über ihn / mit jemand anderem?
      let command = await invoke("hear", { text: heard, followup: false, lastReply: "" });
      if (command === null || command === undefined) {
        setPhase("nicht", 3000);
        statusEl.textContent = "klang nicht nach mir – sag „Nova“ dazu";
        continue;
      }
      if (!command && mine && earlier && Date.now() - earlier.at < 20000) {
        command = earlier.text; // erst geredet, dann „Nova“ gesagt
      }
      earlier = null;
      if (!command) {
        await say(mine ? "Ja, Sir?" : who.name ? `Ja, ${who.name}?` : "Ja? Wer spricht da?");
        setState("listening");
        const b2 = await recordUtterance({ waitForSpeech: 6000 });
        setState("idle");
        if (!b2) continue;
        command = await blobToText(b2);
      }
      if (command) await followUp(await send(command, who), who);
      else setPhase("nicht", 2500);
    } catch (e) {
      toast(`Spracherkennung: ${e}`, 8000);
      await sleep(3000);
    }
  }
  alwaysLoop = false;
  releaseMic();
}

micBtn.addEventListener("click", () => { ensureAudioCtx(); pushToTalk(); });
document.addEventListener("keydown", (e) => {
  const typing = ["INPUT", "TEXTAREA", "SELECT"].includes(document.activeElement.tagName);
  if (e.code === "Space" && !typing && !e.repeat) {
    e.preventDefault();
    ensureAudioCtx();
    pushToTalk();
  } else if (e.key === "Escape") {
    $("#settings").classList.remove("open");
    inputEl.blur();
    if (state === "thinking") invoke("stop_nova").catch(() => {});
  } else if (!typing && e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
    inputEl.focus(); // einfach lostippen
  }
});

$("#composer").addEventListener("submit", (e) => {
  e.preventDefault();
  ensureAudioCtx();
  const text = inputEl.value;
  inputEl.value = "";
  inputEl.blur();
  send(text);
});

// ---------------------------------------------------------------------------
// Erinnerungen & eigene Gedanken -> Hinweis-Karte + Stimme
// ---------------------------------------------------------------------------
const noticeQueue = [];
const NOTICE_TITLE = { termin: "Erinnerung", geburtstag: "Geburtstag", trinken: "Trinken", gedanke: "Idee", handy: "Handy", sicherheit: "Sicherheit" };
listen("nova-notice", (e) => { noticeQueue.push(e.payload); drainNotices(); });
async function drainNotices() {
  if (drainNotices.running) return;
  drainNotices.running = true;
  while (noticeQueue.length) {
    while (state !== "idle") await sleep(300);
    const n = noticeQueue.shift();
    showCard({ id: `hinweis-${Date.now()}`, type: "hinweis", title: NOTICE_TITLE[n.kind] || "Hinweis", text: n.text });
    caption("nova", n.text);
    await say(n.text);
  }
  drainNotices.running = false;
}

// ---------------------------------------------------------------------------
// Einstellungen
// ---------------------------------------------------------------------------
const settingsPanel = $("#settings");
$("#btn-settings").onclick = async () => {
  // Frisch laden: Nova kann Einstellungen selbst ändern (z. B. „nimm die kostenlose Stimme“)
  if (!settingsPanel.classList.contains("open")) {
    try { settings = await invoke("get_settings"); fillSettings(settings); } catch {}
  }
  settingsPanel.classList.toggle("open");
};
$("#btn-close-settings").onclick = () => settingsPanel.classList.remove("open");
$("#btn-new").onclick = async () => {
  await invoke("new_conversation");
  caption("user", "");
  caption("nova", "");
  toast("Neues Gespräch. Das Gedächtnis bleibt.", 3000);
};

const mapToLines = (m) => Object.entries(m || {}).map(([k, v]) => `${k} = ${v}`).join("\n");
const linesToMap = (s) =>
  Object.fromEntries(
    s.split("\n").map((l) => l.split("=")).filter((p) => p.length >= 2 && p[0].trim())
      .map(([k, ...v]) => [k.trim().toLowerCase(), v.join("=").trim()])
  );

// Ist Claude Code für sein Abo eingerichtet?
async function showClaudeStatus() {
  const el = $("#claude-status");
  if (!el) return;
  try {
    const st = await invoke("claude_status");
    el.textContent = { bereit: "Claude Code: bereit ✓", anmelden: "Claude Code: installiert, bitte anmelden", fehlt: "Claude Code: noch nicht installiert" }[st] || st;
  } catch (e) {
    el.textContent = "Claude Code: " + e;
  }
}

async function showChatgptStatus() {
  const el = $("#chatgpt-status");
  if (!el) return;
  try {
    const st = await invoke("chatgpt_status");
    el.textContent = { bereit: "ChatGPT (Codex): bereit ✓", anmelden: "ChatGPT (Codex): installiert, bitte anmelden", fehlt: "ChatGPT (Codex): noch nicht installiert" }[st] || st;
  } catch (e) {
    el.textContent = "ChatGPT: " + e;
  }
}

/** Einstellungen übersichtlich: jeder Bereich zum Auf- und Zuklappen, mit einem Satz, wofür er ist. */
const SECTION_INFO = {
  "Du": "Wie Nova dich nennt.",
  "Gehirn": "Welche KI denkt: Claude- und ChatGPT-Abo, nie Geld ohne dein Ja.",
  "Freie KIs (FreeLLMAPI)": "Kostenlose KIs (Google, Groq, NVIDIA …). Damit denkt Nova meistens.",
  "Video-Studio": "Videos schneiden mit Remotion, FFmpeg und Co.",
  "Zusatz-Dienste (MCP)": "Für Profis: weitere Dienste anbinden. Kann leer bleiben.",
  "Stimme & Zuhören": "Wie Nova klingt und wann es zuhört.",
  "Erinnerungen": "Was Nova sich merkt und wann es dich erinnert.",
  "Selbstständigkeit": "Was Nova von sich aus tun darf.",
  "Discord": "Nova als Discord-Bot.",
  "E-Mail (Gmail)": "Mails lesen; senden nur auf deinen Befehl.",
  "Handy": "Handy koppeln und die Verbindung dazu.",
  "Sicherheit (Wache)": "Schutz vor fremden Zugriffen und Warnungen.",
  "PC": "Programme, Geräte und PC-Einrichtung.",
  "Stream & OBS": "Streamen mit OBS.",
};
function groupSettings() {
  const form = $("#settings-form");
  if (form.dataset.grouped) return;
  form.dataset.grouped = "1";
  let open = true;
  for (const h of [...form.querySelectorAll(":scope > h3")]) {
    const d = document.createElement("details");
    d.className = "group";
    if (open) d.open = true; // der erste Bereich ist offen
    open = false;
    const sum = document.createElement("summary");
    const title = h.textContent.trim();
    sum.innerHTML = `<span class="g-title"></span><span class="g-info"></span>`;
    sum.querySelector(".g-title").textContent = title;
    sum.querySelector(".g-info").textContent = SECTION_INFO[title] || "";
    d.appendChild(sum);
    let n = h.nextElementSibling;
    while (n && n.tagName !== "H3" && n.type !== "submit" && !n.querySelector("[type=submit]") && n.id !== "settings-hint") {
      const next = n.nextElementSibling;
      d.appendChild(n);
      n = next;
    }
    h.replaceWith(d);
  }
}

/** Neben jedem Schlüsselfeld sichtbar: ✓ gespeichert oder noch nicht eingetragen. */
function keyBadge(f, has) {
  let b = f.parentElement.querySelector(":scope > .key-badge");
  if (!b) {
    b = document.createElement("span");
    b.className = "key-badge";
    f.insertAdjacentElement("afterend", b);
  }
  b.textContent = has ? "✓ gespeichert" : "noch nicht eingetragen";
  b.classList.toggle("ok", !!has);
}

function fillSettings(s) {
  groupSettings();
  showClaudeStatus();
  showChatgptStatus();
  for (const f of $("#settings-form").elements) {
    if (!f.name) continue;
    if (f.name.startsWith("obs.")) {
      const v = (s.obs || {})[f.name.slice(4)];
      if (f.type === "password") {
        f.value = "";
        f.placeholder = v ? "gespeichert – leer lassen zum Behalten" : "noch nicht eingetragen";
        keyBadge(f, v);
      } else f.value = v ?? "";
      continue;
    }
    if (f.name === "apps" || f.name === "devices") f.value = mapToLines(s[f.name]);
    else if (f.name === "mcp_servers") f.value = (s.mcp_servers || []).map((m) => [m.name, m.url, m.token].filter(Boolean).join(" | ")).join("\n");
    else if (f.type === "checkbox") f.checked = !!s[f.name];
    else if (f.type === "password") {
      f.value = "";
      const has = { anthropic_api_key: s.has_anthropic_key, elevenlabs_api_key: s.has_elevenlabs_key, cartesia_api_key: s.has_cartesia_key, discord_bot_token: s.has_discord_token, freellm_key: s.has_freellm_key, azure_speech_key: s.has_azure_key, email_app_passwort: s.email_app_passwort === "gespeichert", frei_google_key: s.frei_google_key === "gespeichert", frei_groq_key: s.frei_groq_key === "gespeichert", frei_openrouter_key: s.frei_openrouter_key === "gespeichert" }[f.name];
      f.placeholder = has ? "gespeichert – leer lassen zum Behalten" : "noch nicht eingetragen";
      keyBadge(f, has);
    } else if (s[f.name] !== undefined) f.value = s[f.name];
  }
}

// Stream & OBS: Felder heißen "obs.<feld>"; leere Passwortfelder behalten den gespeicherten Wert
function readObs(f) {
  const obs = { ...(settings.obs || {}) };
  for (const el of f.elements) {
    if (!el.name || !el.name.startsWith("obs.")) continue;
    const k = el.name.slice(4);
    obs[k] = el.type === "number" ? Number(el.value || 2) : el.type === "password" ? el.value.trim() : el.value.trim();
  }
  return obs;
}

$("#settings-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const f = e.target;
  const num = (n) => Number(f[n].value || 0);
  const next = {
    ...settings,
    user_name: f.user_name.value.trim() || "Varo",
    anthropic_api_key: f.anthropic_api_key.value,
    claude_zugang: f.claude_zugang.value,
    chatgpt_abo: f.chatgpt_abo.checked,
    claude_fragen: f.claude_fragen.checked,
    abo_zuerst: f.abo_zuerst.value,
    frei_google_key: f.frei_google_key.value.trim(),
    frei_groq_key: f.frei_groq_key.value.trim(),
    frei_openrouter_key: f.frei_openrouter_key.value.trim(),
    model: f.model.value.trim() || "claude-opus-5-5",
    effort: f.effort.value,
    fallbacks: f.fallbacks.checked,
    elevenlabs_api_key: f.elevenlabs_api_key.value.trim(),
    azure_speech_key: f.azure_speech_key.value.trim(),
    azure_speech_region: f.azure_speech_region.value.trim() || "westeurope",
    azure_voice: f.azure_voice.value.trim() || "de-DE-ConradNeural",
    google_stimme: f.google_stimme.value,
    discord_bot_token: f.discord_bot_token.value,
    discord_user_id: f.discord_user_id.value.trim(),
    elevenlabs_voice_id: f.elevenlabs_voice_id.value.trim(),
    cartesia_api_key: f.cartesia_api_key.value.trim(),
    cartesia_voice_id: f.cartesia_voice_id.value.trim(),
    cartesia_model: f.cartesia_model.value.trim() || "sonic-2",
    voice_engine: f.voice_engine.value,
    home_place: f.home_place.value,
    email_adresse: f.email_adresse.value.trim(),
    email_app_passwort: f.email_app_passwort.value.replace(/\s+/g, ""),
    freellm_mode: f.freellm_mode.value,
    freellm_url: f.freellm_url.value.trim(),
    freellm_key: f.freellm_key.value,
    video_ordner: f.video_ordner.value.trim(),
    listen_mode: f.listen_mode.value,
    follow_up: f.follow_up.checked,
    snap_wake: f.snap_wake.checked,
    voice_lock: f.voice_lock.checked,
    wake_word: f.wake_word.value.trim().toLowerCase() || "nova",
    water_interval_min: num("water_interval_min"),
    proactive_interval_min: num("proactive_interval_min"),
    active_from: num("active_from"),
    active_to: num("active_to"),
    computer_use: f.computer_use.checked,
    skills_auto_approve: f.skills_auto_approve.checked,
    apps: linesToMap(f.apps.value),
    mcp_servers: f.mcp_servers.value.split("\n").map((l) => l.split("|").map((x) => x.trim()))
      .filter((p) => p[0] && p[1]).map(([name, url, token]) => ({ name, url, token: token || "" })),
    devices: linesToMap(f.devices.value),
    obs: readObs(f),
  };
  delete next.has_anthropic_key;
  delete next.has_elevenlabs_key;
  delete next.has_discord_token;
  delete next.has_freellm_key;
  delete next.has_azure_key;
  if (next.elevenlabs_api_key && !next.elevenlabs_api_key.startsWith("sk_")) {
    $("#key-hint").textContent = "Das ist nicht der ElevenLabs-Schlüssel (der beginnt mit sk_). Vermutlich die Schlüssel-ID. Nicht gespeichert.";
    next.elevenlabs_api_key = "";
  }
  delete next.has_handy_app;
  try {
    const firstKey = !settings.has_anthropic_key;
    settings = await invoke("save_settings", { settings: next });
    fillSettings(settings);
    preloadFillers().catch(() => {});
    $("#settings-hint").textContent = "Gespeichert.";
    warnedVoice = false;
    shownProblem = "";
    refreshVoiceStatus();
    if (next.elevenlabs_api_key) $("#key-hint").textContent = await invoke("check_voice_key", {}).catch((e) => String(e));
    setState("idle");
    if (settings.listen_mode === "immer") runAlwaysListening();
    if (firstKey && settings.has_anthropic_key) {
      settingsPanel.classList.remove("open");
      greet();
    }
  } catch (err) {
    $("#settings-hint").textContent = `Fehler: ${err}`;
  }
});

$("#btn-check-key").addEventListener("click", async () => {
  const hint = $("#key-hint");
  hint.textContent = "Prüfe …";
  hint.textContent = await invoke("check_voice_key", { key: $("#settings-form").elevenlabs_api_key.value }).catch((e) => String(e));
});

async function refreshVoiceStatus() {
  const st = await invoke("voice_status").catch(() => null);
  if (!st) return;
  const parts = [`Nova ${st.version}`, `ElevenLabs: ${st.eleven ? "an" : "aus/pausiert"}`, `Azure: ${st.azure ? "eingetragen" : "nicht eingetragen"}`, `PC-Stimme (Piper): ${st.frei}`];
  $("#voice-status").textContent = parts.join(" · ");
}

$("#btn-voices").addEventListener("click", async () => {
  const list = $("#voice-list");
  list.textContent = "Lade …";
  try {
    const voices = await invoke("list_voices");
    list.innerHTML = "";
    for (const v of voices) {
      const b = el("button", "", v.name);
      b.type = "button";
      b.append(el("small", "", (v.category === "premade" ? "gratis · " : "Abo nötig · ") + v.description));
      b.onclick = () => { $("#settings-form").elevenlabs_voice_id.value = v.voice_id; toast(`${v.name} gewählt. Speichern nicht vergessen.`, 3000); };
      list.append(b);
    }
  } catch (e) {
    list.textContent = String(e);
  }
});

// ---------------------------------------------------------------------------
// Nova steuert den PC / verändert sich selbst
// ---------------------------------------------------------------------------
listen("nova-control", (e) => {
  statusEl.textContent = e.payload ? "steuert den PC · Esc stoppt" : STATUS[state]();
});
listen("nova-stopped", () => toast("Gestoppt.", 2500));

// Nova lebt entweder hier am PC oder auf dem Handy
let novaWhere = null;
function setLocation(where) {
  const was = novaWhere;
  novaWhere = where;
  // Umzug sichtbar machen: zum Handy gleitet Nova nach unten weg, vom Handy kommt er von oben herein
  if (was && was !== where) {
    app.classList.remove("arriving", "leaving");
    void app.offsetWidth;
    if (where === "handy") {
      app.classList.add("leaving");
      setTimeout(() => { app.classList.remove("leaving"); app.classList.toggle("away", novaWhere === "handy"); }, 700);
    } else {
      app.classList.remove("away");
      app.classList.add("arriving");
      setTimeout(() => app.classList.remove("arriving"), 900);
    }
  } else {
    app.classList.toggle("away", where === "handy");
  }
  statusEl.textContent = where === "handy" ? "auf deinem Handy · „Nova switch PC“" : STATUS[state]();
}
listen("nova-location", (e) => setLocation(e.payload));
listen("nova-closing", () => { setState("thinking"); statusEl.textContent = "speichert, was ich gelernt habe …"; });

// Nova hat im PC-Ton (z.B. Discord-Call) etwas gehört und antwortet
const overheard = [];
listen("nova-say", (e) => { overheard.push(e.payload); drainOverheard(); });
async function drainOverheard() {
  if (drainOverheard.running) return;
  drainOverheard.running = true;
  while (overheard.length) {
    while (state !== "idle") await sleep(300);
    const { heard, reply } = overheard.shift();
    caption("user", `🔊 ${heard}`);
    caption("nova", reply);
    await say(reply);
  }
  drainOverheard.running = false;
}

// Neue Oberfläche übernommen: neu laden, sobald Nova fertig gesprochen hat.
let reloadPending = false;
listen("nova-reload", async () => {
  if (reloadPending) return;
  reloadPending = true;
  while (state !== "idle") await sleep(300);
  await sleep(600);
  try { sessionStorage.setItem("nova-reloaded", "1"); } catch {}
  invoke("reload_ui");
});

// Stimme einlernen: acht Sätze sprechen, daraus baut Nova deinen Stimmabdruck (bleibt auf dem PC)
const ENROLL = [
  "Nova, wie wird das Wetter morgen?",
  "Nova, setz Milch auf meine Einkaufsliste.",
  "Nova, öffne bitte Spotify.",
  "Nova, was steht heute in meinem Kalender?",
  "Nova, erinnere mich in zehn Minuten an die Wäsche.",
  "Spiel mal etwas entspannte Musik.",
  "Was meinst du, soll ich heute noch rausgehen?",
  "Nova, schreib Max, dass ich später komme.",
];
let enrolling = false;
listen("nova-enroll", () => {
  $("#settings").classList.add("open");
  waitIdle().then(() => $("#btn-enroll").click());
});
async function waitIdle() { while (state !== "idle") await sleep(200); }

$("#btn-enroll").addEventListener("click", async () => {
  if (enrolling || state !== "idle") return;
  const hint = $("#enroll-hint");
  if (!(await initMic())) return;
  enrolling = true;
  ensureAudioCtx();
  const samples = [];
  let tries = 0;
  setState("listening");
  try {
    while (samples.length < ENROLL.length && tries < 14) {
      tries++;
      hint.textContent = `Satz ${samples.length + 1} von ${ENROLL.length}, bitte normal sprechen: „${ENROLL[samples.length]}“`;
      const blob = await recordUtterance({ waitForSpeech: 8000 });
      const f = blob ? await invoke("voice_features", { pcmB64: await blobToPcm16(blob) }) : null;
      if (f) samples.push(f);
      else { hint.textContent = "Nichts gehört, nochmal."; await sleep(1200); }
    }
    if (samples.length >= 3) {
      settings = await invoke("voice_enroll", { samples });
      fillSettings(settings);
      hint.textContent = "Fertig: Nova kennt jetzt deine Stimme und lernt beim Benutzen weiter dazu. Fremde dürfen mit Nova plaudern, aber nur du gibst Befehle.";
    } else hint.textContent = "Hat nicht geklappt, bitte in ruhiger Umgebung nochmal versuchen.";
  } catch (e) {
    hint.textContent = `Einlernen: ${e}`;
  } finally {
    enrolling = false;
    setState("idle");
  }
});

$("#btn-size").addEventListener("click", () => invoke("toggle_corner").catch((e) => toast(String(e))));
function applyCompact() {
  const compact = window.innerWidth < 520;
  document.body.classList.toggle("compact", compact);
  inputEl.placeholder = compact ? "Schreiben …" : "Schreiben – oder Leertaste zum Sprechen";
}
window.addEventListener("resize", applyCompact);
applyCompact();

$("#btn-pair-phone").addEventListener("click", async () => {
  try {
    const code = await invoke("pair_phone");
    $("#pair-info").textContent = `Code in der Nova-App eingeben: ${code} (10 Minuten gültig)`;
  } catch (e) {
    toast(String(e));
  }
});

// Wache: Status zeigen, Sicherheitssperre an/aus (aufheben geht nur hier am PC)
function showSecurity(st) {
  const box = $("#security-status");
  if (!box || !st) return;
  box.innerHTML = "";
  const head = document.createElement("p");
  head.textContent = st.sperre ? "Sicherheitssperre ist AN: Handy, Fernverbindung und Koppeln sind zu." : "Alles normal. Wache aktiv.";
  box.append(head);
  for (const b of st.gesperrte_ips || []) {
    const p = document.createElement("small");
    p.textContent = `Gesperrt: ${b.ip} bis ${b.bis} – ${b.grund}`;
    box.append(p, document.createElement("br"));
  }
  for (const ev of (st.ereignisse || []).slice(0, 12)) {
    const p = document.createElement("small");
    p.textContent = `${ev.zeit} · ${ev.stufe} · ${ev.text} (${ev.quelle})`;
    box.append(p, document.createElement("br"));
  }
}
async function loadSecurity() { try { showSecurity(await invoke("security_status")); } catch {} }
$("#btn-settings").addEventListener("click", loadSecurity);
$("#btn-security-lock").addEventListener("click", async () => { try { showSecurity(await invoke("security_lock")); } catch (e) { toast(String(e)); } });
$("#btn-security-unlock").addEventListener("click", async () => {
  if (!confirm("Sicherheitssperre wirklich aufheben?")) return;
  try { showSecurity(await invoke("security_unlock")); toast("Sperre aufgehoben.", 4000); } catch (e) { toast(String(e)); }
});

$("#btn-chatgpt").addEventListener("click", async () => {
  try {
    await invoke("chatgpt_einrichten");
    toast("Ein Fenster öffnet sich: Mit deinem ChatGPT-Konto anmelden, nicht mit API-Schlüssel.", 15000);
    setTimeout(showChatgptStatus, 60000);
  } catch (e) {
    toast(String(e));
  }
});

$("#btn-claude").addEventListener("click", async () => {
  try {
    await invoke("claude_einrichten");
    toast("Ein Fenster öffnet sich: Mit deinem Claude-Konto (Max) anmelden, nicht mit API-Schlüssel. Danach /exit.", 15000);
    setTimeout(showClaudeStatus, 60000);
  } catch (e) {
    toast(String(e));
  }
});

$("#btn-autologon").addEventListener("click", async () => {
  try {
    await invoke("autologon_setup");
    toast("Windows fragt nach Admin-Rechten: Ja. Dann öffnet sich „Autologon“: Passwort eintippen, „Enable“.", 12000);
  } catch (e) {
    toast(String(e));
  }
});

$("#btn-pc-setup").addEventListener("click", async () => {
  try {
    await invoke("pc_setup");
    toast("Windows fragt gleich nach Admin-Rechten: mit Ja bestätigen.", 8000);
  } catch (e) {
    toast(String(e));
  }
});

$("#btn-reset-ui").addEventListener("click", async () => {
  if (!confirm("Novas Aussehen auf das Original zurücksetzen?")) return;
  try { sessionStorage.setItem("nova-reloaded", "1"); } catch {}
  await invoke("reset_ui").catch((e) => toast(String(e)));
});

// ---------------------------------------------------------------------------
// Start
// ---------------------------------------------------------------------------
function tickClock() {
  const now = new Date();
  $("#clock").textContent =
    now.toLocaleDateString("de-DE", { weekday: "long", day: "numeric", month: "long" }) + "  ·  " +
    now.toLocaleTimeString("de-DE", { hour: "2-digit", minute: "2-digit" });
}

async function greet() {
  setState("thinking");
  const hello = await invoke("greet");
  setState("idle");
  if (hello) {
    caption("nova", hello);
    await say(hello);
  }
}

async function start() {
  // Melden, dass die Oberfläche läuft (sonst lädt die App nach ein paar Sekunden das Original)
  const broken = await invoke("ui_ready").catch(() => null);
  let reloaded = false;
  try { reloaded = sessionStorage.getItem("nova-reloaded") === "1"; sessionStorage.removeItem("nova-reloaded"); } catch {}
  resizeCanvas();
  requestAnimationFrame(drawEyes);
  tickClock();
  setInterval(tickClock, 10_000);
  setInterval(refreshLiveCards, 5 * 60_000);

  settings = await invoke("get_settings");
  fillSettings(settings);
  refreshVoiceStatus();
  setTimeout(() => preloadFillers().catch(() => {}), 5000);
  setLocation(await invoke("get_location").catch(() => "pc"));
  setState("idle");

  if (!settings.has_anthropic_key) {
    settingsPanel.classList.add("open");
    caption("nova", `Hallo ${settings.user_name}. Ich bin Nova. Trag rechts deinen Anthropic-Schlüssel ein, dann kann ich loslegen.`);
    return;
  }
  if (broken) {
    caption("nova", broken);
    say(broken);
  } else if (!reloaded) {
    await greet();
  }
  if (settings.listen_mode === "immer") runAlwaysListening();
}

start().catch((e) => caption("nova", `Startfehler: ${e}`));
