"use strict";

// ---------------------------------------------------------------------------
// Verbindung zum Rust-Kern
// ---------------------------------------------------------------------------
const tauri = window.__TAURI__;
const invoke = (cmd, args) => tauri.core.invoke(cmd, args);
const listen = (evt, cb) => tauri.event.listen(evt, cb);

const $ = (sel) => document.querySelector(sel);
const chatEl = $("#chat");
const statusEl = $("#status");
const inputEl = $("#input");
const micBtn = $("#btn-mic");

let settings = null;
let state = "idle"; // idle | listening | thinking | speaking
let warnedVoice = false;

// ---------------------------------------------------------------------------
// Novas Gesicht (Canvas)
// ---------------------------------------------------------------------------
const canvas = $("#face");
const ctx = canvas.getContext("2d");
let level = 0; // 0..1 – Lautstärke (Mikro oder Novas Stimme)
let smooth = 0;
let blink = 0;
let nextBlink = performance.now() + 3000;

const COLORS = {
  idle: [56, 214, 255],
  listening: [61, 255, 176],
  thinking: [123, 107, 255],
  speaking: [56, 214, 255],
};
let color = [...COLORS.idle];

function resizeCanvas() {
  const r = canvas.getBoundingClientRect();
  const dpr = window.devicePixelRatio || 1;
  canvas.width = r.width * dpr;
  canvas.height = r.height * dpr;
}
window.addEventListener("resize", resizeCanvas);

function drawFace(t) {
  const w = canvas.width, h = canvas.height;
  const cx = w / 2, cy = h / 2, R = Math.min(w, h) * 0.32;
  ctx.clearRect(0, 0, w, h);

  smooth += (level - smooth) * 0.25;
  const target = COLORS[state] || COLORS.idle;
  color = color.map((c, i) => c + (target[i] - c) * 0.06);
  const [r, g, b] = color.map(Math.round);
  const rgba = (a) => `rgba(${r},${g},${b},${a})`;

  // Glühen
  const glow = ctx.createRadialGradient(cx, cy, R * 0.2, cx, cy, R * 1.9);
  glow.addColorStop(0, rgba(0.35 + smooth * 0.3));
  glow.addColorStop(1, rgba(0));
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, w, h);

  // Wellen-Ringe
  const time = t / 1000;
  const rings = 4;
  for (let k = 0; k < rings; k++) {
    ctx.beginPath();
    const amp = R * (0.02 + smooth * 0.18) * (1 - k * 0.15);
    const speed = state === "thinking" ? 2.4 : 1;
    for (let i = 0; i <= 120; i++) {
      const a = (i / 120) * Math.PI * 2;
      const n =
        Math.sin(a * (3 + k) + time * speed * (1.3 + k * 0.4)) * amp +
        Math.sin(a * 7 - time * speed * 2.1 + k) * amp * 0.4;
      const rr = R * (1 + k * 0.09) + n + Math.sin(time * 1.2) * R * 0.015;
      const x = cx + Math.cos(a) * rr, y = cy + Math.sin(a) * rr;
      i ? ctx.lineTo(x, y) : ctx.moveTo(x, y);
    }
    ctx.closePath();
    ctx.strokeStyle = rgba(0.75 - k * 0.16);
    ctx.lineWidth = (k === 0 ? 3 : 1.5) * (window.devicePixelRatio || 1);
    ctx.shadowColor = rgba(0.9);
    ctx.shadowBlur = 18;
    ctx.stroke();
  }
  ctx.shadowBlur = 0;

  // Kern
  const core = ctx.createRadialGradient(cx, cy - R * 0.2, R * 0.1, cx, cy, R);
  core.addColorStop(0, "rgba(14,26,48,0.95)");
  core.addColorStop(1, "rgba(5,8,16,0.95)");
  ctx.fillStyle = core;
  ctx.beginPath();
  ctx.arc(cx, cy, R * 0.94, 0, Math.PI * 2);
  ctx.fill();

  // Augen (blinzeln ab und zu)
  if (t > nextBlink) { blink = 1; nextBlink = t + 2500 + Math.random() * 4000; }
  blink = Math.max(0, blink - 0.12);
  const eyeH = R * 0.11 * (1 - Math.sin(blink * Math.PI) * 0.9);
  const eyeW = R * 0.2;
  const lookX = state === "thinking" ? Math.sin(time * 2) * R * 0.06 : 0;
  const eyeY = cy - R * 0.08 - (state === "listening" ? R * 0.03 : 0);
  ctx.fillStyle = rgba(0.95);
  ctx.shadowColor = rgba(1);
  ctx.shadowBlur = 20;
  for (const side of [-1, 1]) {
    const ex = cx + side * R * 0.3 + lookX;
    roundRect(ex - eyeW / 2, eyeY - eyeH / 2, eyeW, eyeH, eyeH / 2);
  }
  // Mund: bewegt sich beim Sprechen
  if (state === "speaking") {
    const mw = R * 0.3, mh = R * (0.02 + smooth * 0.18);
    roundRect(cx - mw / 2, cy + R * 0.3 - mh / 2, mw, mh, mh / 2);
  } else {
    ctx.beginPath();
    ctx.lineWidth = 3 * (window.devicePixelRatio || 1);
    ctx.strokeStyle = rgba(0.7);
    ctx.arc(cx, cy + R * 0.12, R * 0.22, Math.PI * 0.25, Math.PI * 0.75);
    ctx.stroke();
  }
  ctx.shadowBlur = 0;
  requestAnimationFrame(drawFace);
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

const STATUS_TEXT = {
  idle: () => (settings && settings.listen_mode === "immer" ? `Sag „${cap(settings.wake_word)}, …“` : "Bereit"),
  listening: () => "Ich höre zu …",
  thinking: () => "Denke nach …",
  speaking: () => "Spreche …",
};
function setState(s) {
  state = s;
  statusEl.textContent = STATUS_TEXT[s]();
  micBtn.classList.toggle("active", s === "listening");
  invoke("set_busy", { busy: s !== "idle" }).catch(() => {});
}
const cap = (s) => (s ? s[0].toUpperCase() + s.slice(1) : s);

// ---------------------------------------------------------------------------
// Chat
// ---------------------------------------------------------------------------
function addMsg(who, text, tag) {
  const el = document.createElement("div");
  el.className = `msg ${who}` + (tag ? " notice" : "");
  if (tag) {
    const t = document.createElement("span");
    t.className = "tag";
    t.textContent = tag;
    el.appendChild(t);
  }
  el.appendChild(document.createTextNode(text));
  chatEl.appendChild(el);
  chatEl.scrollTop = chatEl.scrollHeight;
}

function toast(text, ms = 5000) {
  const el = $("#toast");
  el.textContent = text;
  el.classList.add("show");
  clearTimeout(toast._t);
  toast._t = setTimeout(() => el.classList.remove("show"), ms);
}

async function send(text) {
  text = text.trim();
  if (!text) return;
  addMsg("user", text);
  setState("thinking");
  try {
    const reply = await invoke("ask", { text });
    if (reply) {
      addMsg("nova", reply);
      await say(reply);
    }
  } catch (e) {
    addMsg("nova", `Fehler: ${e}`);
  } finally {
    setState("idle");
    refreshSide();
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

async function say(text) {
  setState("speaking");
  try {
    const b64 = await invoke("speak", { text });
    await playMp3(b64);
  } catch (e) {
    if (!warnedVoice) {
      toast(`ElevenLabs: ${e} – ich nutze die Windows-Stimme.`, 8000);
      warnedVoice = true;
    }
    await speakFallback(text);
  }
  setState("idle");
}

function playMp3(b64) {
  return new Promise((resolve) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const url = URL.createObjectURL(new Blob([bytes], { type: "audio/mpeg" }));
    const audio = new Audio(url);
    const ac = ensureAudioCtx();
    if (ac.state !== "running") {
      // Noch keine Nutzer-Interaktion: ohne Analyse abspielen, Mund simuliert bewegen
      const pulse = setInterval(() => (level = 0.2 + Math.random() * 0.5), 90);
      const end = () => { clearInterval(pulse); level = 0; URL.revokeObjectURL(url); resolve(); };
      audio.onended = end;
      audio.onerror = end;
      audio.play().catch(end);
      return;
    }
    const src = ac.createMediaElementSource(audio);
    const an = ac.createAnalyser();
    an.fftSize = 512;
    src.connect(an);
    an.connect(ac.destination);
    const buf = new Uint8Array(an.fftSize);
    let alive = true;
    const meter = () => {
      if (!alive) return;
      an.getByteTimeDomainData(buf);
      let sum = 0;
      for (const v of buf) sum += ((v - 128) / 128) ** 2;
      level = Math.min(1, Math.sqrt(sum / buf.length) * 4);
      requestAnimationFrame(meter);
    };
    const done = () => { alive = false; level = 0; URL.revokeObjectURL(url); resolve(); };
    audio.onended = done;
    audio.onerror = done;
    audio.play().then(meter).catch(done);
  });
}

function speakFallback(text) {
  return new Promise((resolve) => {
    if (!("speechSynthesis" in window)) return resolve();
    const u = new SpeechSynthesisUtterance(text);
    u.lang = "de-DE";
    const voice = speechSynthesis.getVoices().find((v) => v.lang && v.lang.startsWith("de"));
    if (voice) u.voice = voice;
    let pulse = setInterval(() => (level = 0.2 + Math.random() * 0.5), 90);
    u.onend = u.onerror = () => { clearInterval(pulse); level = 0; resolve(); };
    speechSynthesis.speak(u);
  });
}

// ---------------------------------------------------------------------------
// Mikrofon: Aufnahme mit automatischem Ende bei Stille
// ---------------------------------------------------------------------------
let micStream = null, micAnalyser = null, micBuf = null;
let noiseFloor = 0.01;

async function initMic() {
  if (micStream) return true;
  try {
    micStream = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    });
  } catch (e) {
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

function micLevel() {
  micAnalyser.getByteTimeDomainData(micBuf);
  let sum = 0;
  for (const v of micBuf) sum += ((v - 128) / 128) ** 2;
  return Math.sqrt(sum / micBuf.length);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * Nimmt einen Satz auf.
 * waitForSpeech: wie lange auf den Sprechbeginn gewartet wird (ms, Infinity = ewig)
 * Gibt einen Blob zurück oder null (nichts gesagt / abgebrochen).
 */
async function recordUtterance({ waitForSpeech = 6000, maxMs = 15000, cancel = () => false } = {}) {
  const threshold = () => Math.max(0.025, noiseFloor * 3);
  const startWait = performance.now();
  // 1) Auf Sprache warten
  while (true) {
    if (cancel()) return null;
    const l = micLevel();
    if (state === "listening") level = Math.min(1, l * 6);
    if (l > threshold()) break;
    noiseFloor = noiseFloor * 0.98 + l * 0.02;
    if (performance.now() - startWait > waitForSpeech) return null;
    await sleep(40);
  }
  // 2) Aufnehmen bis ~0,9 s Stille
  const mime = MediaRecorder.isTypeSupported("audio/webm;codecs=opus") ? "audio/webm;codecs=opus" : "audio/webm";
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
    if (l > threshold() * 0.7) lastLoud = performance.now();
    if (performance.now() - lastLoud > 900) break;
    await sleep(40);
  }
  rec.stop();
  await stopped;
  level = 0;
  if (cancel() || lastLoud - t0 < 250) return null; // zu kurz = Geräusch
  return new Blob(chunks, { type: mime });
}

async function blobToText(blob) {
  const buf = new Uint8Array(await blob.arrayBuffer());
  let bin = "";
  for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
  return invoke("transcribe", { audioB64: btoa(bin), mime: blob.type.split(";")[0] });
}

// Knopfdruck / Leertaste
let pttActive = false;
async function pushToTalk() {
  if (state !== "idle" || pttActive) {
    pttActive = false; // zweiter Druck beendet
    return;
  }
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
  } catch (e) {
    pttActive = false;
    setState("idle");
    toast(`Spracherkennung: ${e}`, 8000);
  }
}

// Dauerhaft auf das Weckwort hören
let alwaysLoop = false;
async function runAlwaysListening() {
  if (alwaysLoop || !(await initMic())) return;
  alwaysLoop = true;
  while (settings && settings.listen_mode === "immer") {
    if (state !== "idle") { await sleep(200); continue; }
    try {
      const blob = await recordUtterance({ waitForSpeech: Infinity, cancel: () => state !== "idle" || settings.listen_mode !== "immer" });
      if (!blob) continue;
      const heard = await blobToText(blob);
      let command = await invoke("check_wake", { text: heard || "" });
      if (command === null || command === undefined) continue; // kein "Nova" -> ignorieren
      if (!command) {
        await say("Ja, Sir?");
        setState("listening");
        const b2 = await recordUtterance({ waitForSpeech: 6000 });
        setState("idle");
        if (!b2) continue;
        command = await blobToText(b2);
      }
      if (command) await send(command);
    } catch (e) {
      toast(`Spracherkennung: ${e}`, 8000);
      await sleep(3000);
    }
  }
  alwaysLoop = false;
}

micBtn.addEventListener("click", () => { ensureAudioCtx(); pushToTalk(); });
document.addEventListener("keydown", (e) => {
  const typing = ["INPUT", "TEXTAREA", "SELECT"].includes(document.activeElement.tagName);
  if (e.code === "Space" && !typing && !e.repeat) {
    e.preventDefault();
    ensureAudioCtx();
    pushToTalk();
  }
});

$("#composer").addEventListener("submit", (e) => {
  e.preventDefault();
  ensureAudioCtx();
  const text = inputEl.value;
  inputEl.value = "";
  send(text);
});

$("#btn-new").addEventListener("click", async () => {
  await invoke("new_conversation");
  chatEl.innerHTML = "";
  toast("Neues Gespräch. Dein Gedächtnis bleibt erhalten.", 3000);
});

// ---------------------------------------------------------------------------
// Erinnerungen & eigene Gedanken vom Rust-Kern
// ---------------------------------------------------------------------------
const noticeQueue = [];
const TAGS = { termin: "Erinnerung", geburtstag: "Geburtstag", trinken: "Trinken", gedanke: "Nova denkt mit" };
listen("nova-notice", (e) => {
  noticeQueue.push(e.payload);
  drainNotices();
});
async function drainNotices() {
  if (drainNotices.running) return;
  drainNotices.running = true;
  while (noticeQueue.length) {
    while (state !== "idle") await sleep(300);
    const n = noticeQueue.shift();
    addMsg("nova", n.text, TAGS[n.kind] || "Hinweis");
    await say(n.text);
  }
  drainNotices.running = false;
  refreshSide();
}

// ---------------------------------------------------------------------------
// Seitenleiste
// ---------------------------------------------------------------------------
document.querySelectorAll(".tab").forEach((btn) =>
  btn.addEventListener("click", () => showTab(btn.dataset.tab))
);
function showTab(name) {
  document.querySelectorAll(".tab").forEach((b) => b.classList.toggle("active", b.dataset.tab === name));
  document.querySelectorAll(".panel").forEach((p) => p.classList.toggle("active", p.id === `tab-${name}`));
}

const DAY_FMT = new Intl.DateTimeFormat("de-DE", { weekday: "long", day: "2-digit", month: "long" });
const REC_LABEL = { taeglich: "täglich", woechentlich: "wöchentlich", monatlich: "monatlich", jaehrlich: "jährlich" };
const KIND_LABEL = { termin: "Termin", geburtstag: "Geburtstag", erinnerung: "Erinnerung", aufgabe: "Aufgabe" };

async function refreshCalendar() {
  const list = $("#cal-list");
  try {
    const occ = await invoke("list_events", { days: 30 });
    list.innerHTML = "";
    if (!occ.length) {
      list.innerHTML = '<div class="empty">Nichts geplant. Sag Nova einfach Bescheid.</div>';
      return;
    }
    let lastDay = "";
    for (const o of occ) {
      const d = new Date(o.start);
      const day = DAY_FMT.format(d);
      if (day !== lastDay) {
        const h = document.createElement("div");
        h.className = "day";
        h.textContent = day;
        list.appendChild(h);
        lastDay = day;
      }
      const item = document.createElement("div");
      item.className = "item";
      const time = document.createElement("span");
      time.className = "time";
      time.textContent = o.kind === "geburtstag" ? "🎂" : d.toTimeString().slice(0, 5);
      const what = document.createElement("div");
      what.className = "what";
      what.textContent = o.title;
      const small = document.createElement("small");
      small.textContent = KIND_LABEL[o.kind] + (o.recurrence !== "keine" ? ` · ${REC_LABEL[o.recurrence] || o.recurrence}` : "");
      what.appendChild(small);
      const x = document.createElement("button");
      x.className = "x";
      x.title = "Löschen (inkl. Wiederholungen)";
      x.textContent = "✕";
      x.onclick = async () => {
        if (confirm(`„${o.title}“ wirklich löschen?`)) {
          await invoke("delete_event", { id: o.event_id });
          refreshCalendar();
        }
      };
      item.append(time, what, x);
      list.appendChild(item);
    }
  } catch (e) {
    list.textContent = `Fehler: ${e}`;
  }
}

async function refreshMemory() {
  const focus = await invoke("get_focus");
  $("#mem-focus").textContent = focus || "–";
  $("#focus").textContent = focus ? `Fokus: ${focus}` : "";
  const list = $("#mem-list");
  const facts = await invoke("list_facts");
  list.innerHTML = "";
  if (!facts.length) {
    list.innerHTML = '<div class="empty">Noch nichts. Erzähl Nova von dir.</div>';
    return;
  }
  for (const f of facts) {
    const item = document.createElement("div");
    item.className = "item";
    const badge = document.createElement("span");
    badge.className = "badge";
    badge.textContent = f.category;
    const what = document.createElement("div");
    what.className = "what";
    what.textContent = f.content;
    const x = document.createElement("button");
    x.className = "x";
    x.title = "Vergessen";
    x.textContent = "✕";
    x.onclick = async () => { await invoke("forget_fact", { id: f.id }); refreshMemory(); };
    item.append(badge, what, x);
    list.appendChild(item);
  }
}

function refreshSide() {
  refreshCalendar();
  refreshMemory().catch(() => {});
}
$("#btn-refresh-cal").onclick = refreshCalendar;
$("#btn-refresh-mem").onclick = refreshMemory;

$("#cal-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const f = e.target;
  try {
    await invoke("add_event", {
      title: f.title.value,
      start: f.start.value,
      kind: f.kind.value,
      recurrence: f.recurrence.value,
      remindMinutesBefore: f.remind.value === "" ? null : Number(f.remind.value),
    });
    f.reset();
    refreshCalendar();
  } catch (err) {
    toast(String(err));
  }
});

// Einstellungen
const mapToLines = (m) => Object.entries(m || {}).map(([k, v]) => `${k} = ${v}`).join("\n");
const linesToMap = (s) =>
  Object.fromEntries(
    s.split("\n")
      .map((l) => l.split("="))
      .filter((p) => p.length >= 2 && p[0].trim())
      .map(([k, ...v]) => [k.trim().toLowerCase(), v.join("=").trim()])
  );

function fillSettings(s) {
  const f = $("#settings-form");
  for (const el of f.elements) {
    if (!el.name) continue;
    if (el.name === "apps" || el.name === "devices") el.value = mapToLines(s[el.name]);
    else if (el.type === "checkbox") el.checked = !!s[el.name];
    else if (el.type === "password") {
      el.value = "";
      const has = el.name === "anthropic_api_key" ? s.has_anthropic_key : s.has_elevenlabs_key;
      el.placeholder = has ? "gespeichert – leer lassen zum Behalten" : "noch nicht eingetragen";
    } else if (s[el.name] !== undefined) el.value = s[el.name];
  }
}

$("#settings-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const f = e.target;
  const num = (n) => Number(f[n].value || 0);
  const next = {
    ...settings,
    user_name: f.user_name.value.trim() || "Varo",
    anthropic_api_key: f.anthropic_api_key.value,
    model: f.model.value.trim() || "claude-opus-5-5",
    effort: f.effort.value,
    fallbacks: f.fallbacks.checked,
    elevenlabs_api_key: f.elevenlabs_api_key.value,
    elevenlabs_voice_id: f.elevenlabs_voice_id.value.trim(),
    listen_mode: f.listen_mode.value,
    wake_word: f.wake_word.value.trim().toLowerCase() || "nova",
    water_interval_min: num("water_interval_min"),
    proactive_interval_min: num("proactive_interval_min"),
    active_from: num("active_from"),
    active_to: num("active_to"),
    apps: linesToMap(f.apps.value),
    devices: linesToMap(f.devices.value),
  };
  delete next.has_anthropic_key;
  delete next.has_elevenlabs_key;
  try {
    settings = await invoke("save_settings", { settings: next });
    fillSettings(settings);
    $("#settings-hint").textContent = "Gespeichert.";
    warnedVoice = false;
    setState("idle");
    if (settings.listen_mode === "immer") runAlwaysListening();
  } catch (err) {
    $("#settings-hint").textContent = `Fehler: ${err}`;
  }
});

$("#btn-voices").addEventListener("click", async () => {
  const list = $("#voice-list");
  list.textContent = "Lade …";
  try {
    const voices = await invoke("list_voices");
    list.innerHTML = "";
    for (const v of voices) {
      const item = document.createElement("div");
      item.className = "item";
      const what = document.createElement("div");
      what.className = "what";
      what.textContent = v.name;
      const small = document.createElement("small");
      small.textContent = (v.category === "premade" ? "gratis · " : "Abo nötig · ") + v.description;
      what.appendChild(small);
      item.appendChild(what);
      item.onclick = () => { $("#settings-form").elevenlabs_voice_id.value = v.voice_id; toast(`${v.name} gewählt – Speichern nicht vergessen.`, 3000); };
      list.appendChild(item);
    }
  } catch (e) {
    list.textContent = String(e);
  }
});

// ---------------------------------------------------------------------------
// Start
// ---------------------------------------------------------------------------
function tickClock() {
  const now = new Date();
  $("#clock").textContent = now.toLocaleDateString("de-DE", { weekday: "short", day: "2-digit", month: "2-digit" }) +
    "  " + now.toLocaleTimeString("de-DE", { hour: "2-digit", minute: "2-digit" });
}

async function start() {
  resizeCanvas();
  requestAnimationFrame(drawFace);
  tickClock();
  setInterval(tickClock, 10_000);
  setInterval(refreshCalendar, 5 * 60_000);

  settings = await invoke("get_settings");
  fillSettings(settings);
  setState("idle");
  refreshSide();

  if (!settings.has_anthropic_key) {
    showTab("einstellungen");
    addMsg("nova", `Hallo ${settings.user_name}! Ich bin Nova. Damit ich denken kann, trag rechts bitte deinen Anthropic API-Schlüssel ein. Für meine Stimme brauche ich außerdem einen ElevenLabs-Schlüssel.`);
    return;
  }
  setState("thinking");
  const hello = await invoke("greet");
  setState("idle");
  if (hello) {
    addMsg("nova", hello);
    await say(hello);
  }
  if (settings.listen_mode === "immer") runAlwaysListening();
}

start().catch((e) => addMsg("nova", `Startfehler: ${e}`));
