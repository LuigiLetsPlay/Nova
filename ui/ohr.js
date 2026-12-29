// ---------------------------------------------------------------------------
// Novas „Ohr“: alles lokal auf dem PC, ohne Internet.
//  • Weckwort „Nova“ (openWakeWord-Technik: Mel-Spektrum → Sprach-Embedding → kleines eigenes Netz)
//  • Silero-VAD (wie RealtimeSTT): erkennt echte Sprache statt nur Lautstärke → merkt sofort, wann er fertig ist,
//    und Lüfter/Musik halten die Aufnahme nicht mehr offen.
// Modelle liegen in ui/ohr/ (openWakeWord + Silero: Apache-2.0 / MIT). Läuft mit onnxruntime-web (WASM).
// ---------------------------------------------------------------------------
const ohr = {
  bereit: false, fehler: "", vad: 0, sprichtBis: 0, wachAm: 0, wert: 0, vorlagen: [],
  hoerer: new Set(),            // Wer den 16-kHz-Ton mitbekommt (z. B. Live)
  schwelle: 0.6, vorlagenSchwelle: 0.9,
};
window.ohr = ohr;

(async function ohrStart() {
  try {
    if (!window.ort) throw new Error("onnxruntime fehlt");
    ort.env.wasm.numThreads = 1;
    ort.env.wasm.wasmPaths = new URL("vendor/ort/", location.href).href;
    const opt = { executionProviders: ["wasm"] };
    const [mel, emb, vad, netz] = await Promise.all([
      ort.InferenceSession.create("ohr/melspectrogram.onnx", opt),
      ort.InferenceSession.create("ohr/embedding_model.onnx", opt),
      ort.InferenceSession.create("ohr/silero_vad.onnx", opt),
      fetch("ohr/nova_weckwort.json").then((r) => r.json()),
    ]);
    const f32 = (b64) => { const s = atob(b64), u = new Uint8Array(s.length); for (let i = 0; i < s.length; i++) u[i] = s.charCodeAt(i); return new Float32Array(u.buffer); };
    Object.assign(ohr, { mel, emb, vadS: vad, netz: { H: netz.hidden, mu: f32(netz.mu), sd: f32(netz.sd), W1: f32(netz.W1), b1: f32(netz.b1), W2: f32(netz.W2), b2: f32(netz.b2) } });
    if (netz.schwelle) ohr.schwelle = netz.schwelle;
    try { ohr.vorlagen = JSON.parse(localStorage.getItem("nova-weckwort-vorlagen") || "[]").map((a) => Float32Array.from(a)); } catch {}
    ohr.geladen = true;
    await ohrMikroHolen();
  } catch (e) {
    ohr.fehler = String(e && e.message || e);
    console.warn("Ohr:", ohr.fehler);
    try { invoke("log_ereignis", { text: `Ohr aus: ${ohr.fehler}` }).catch(() => {}); } catch {}
  }
})();

// Warum das Mikrofon nicht geht, in Worten (der Browser nennt nur einen Fehlernamen)
function mikroGrund(e) {
  const n = (e && e.name) || "";
  if (n === "NotAllowedError" || n === "SecurityError") return "Nova darf nicht ans Mikrofon. Prüf in Windows: Einstellungen → Datenschutz und Sicherheit → Mikrofon → „Desktop-Apps den Zugriff auf Ihr Mikrofon erlauben“.";
  if (n === "NotFoundError" || n === "OverconstrainedError") return "Windows meldet kein Mikrofon. Ist es eingesteckt und unter Einstellungen → System → Sound als Eingabegerät gewählt?";
  if (n === "NotReadableError" || n === "AbortError") return "Windows gibt das Mikrofon nicht her (ein anderes Programm hält es fest oder der Treiber hängt).";
  return `Mikrofon geht nicht: ${String((e && e.message) || e || "unbekannter Fehler").slice(0, 120)}`;
}
window.mikroGrund = mikroGrund;

// Mikrofon holen und dranbleiben: Klappt es nicht (Freigabe noch nicht da, Gerät fehlt), versucht Nova es weiter,
// statt bis zum Neustart taub zu bleiben. Jeder neue Grund wird einmal gezeigt und ins Protokoll geschrieben.
let ohrHolt = false;
async function ohrMikroHolen() {
  if (ohrHolt) return;
  ohrHolt = true;
  try {
    for (let n = 0; ; n++) {
      try {
        await ohrMikro();
        const warWeg = !!ohr.mikroFehler;
        ohr.fehler = ""; ohr.mikroFehler = ""; ohr.bereit = true;
        try { invoke("log_ereignis", { text: `Ohr bereit${warWeg ? " (Mikrofon ist jetzt da)" : ""}: Weckwort „Nova“ + Sprach-Erkennung (Silero) laufen lokal${ohr.vorlagen.length ? `, ${ohr.vorlagen.length} eigene Beispiele` : ""}` }).catch(() => {}); } catch {}
        if (warWeg && typeof toast === "function") toast("Mikrofon ist da. Ich höre wieder zu.", 5000);
        return;
      } catch (e) {
        const g = mikroGrund(e);
        if (g !== ohr.mikroFehler) {
          ohr.mikroFehler = g; ohr.fehler = g;
          console.warn("Ohr:", g);
          try { invoke("log_ereignis", { text: `Ohr wartet aufs Mikrofon: ${g} [${(e && e.name) || "Fehler"}]` }).catch(() => {}); } catch {}
          if (typeof toast === "function") toast(g, 12000);
        }
        await new Promise((r) => setTimeout(r, n < 8 ? 3000 : 15000));
      }
    }
  } finally { ohrHolt = false; }
}
// Anderes Mikrofon gewählt: das alte loslassen und das neue holen
window.ohrMikroNeu = () => {
  if (!ohr.geladen) return;
  ohr.bereit = false;
  try { ohr.ctx && ohr.ctx.close(); } catch {}
  try { for (const t of ohr.stream ? ohr.stream.getTracks() : []) { t.removeEventListener("ended", ohrMikroWeg); t.stop(); } } catch {}
  ohr.mikroFehler = ""; ohr.fehler = "";
  ohrMikroHolen();
};
// Kommt 40 Sekunden lang überhaupt kein Signal (nicht einmal Rauschen), ist das Mikrofon tot oder stumm: einmal sagen
setInterval(() => {
  if (!ohr.bereit || ohr.stilleGesagt || !ohr.seit || Date.now() - ohr.seit < 40000 || ohr.tonAm) return;
  ohr.stilleGesagt = true;
  const t = `Vom Mikrofon „${ohr.geraet || "?"}“ kommt gar kein Ton bei mir an. Ist es stumm? Sonst: Einstellungen → Stimme & Zuhören → Mikrofon wählen oder „Hör-Test“ drücken.`;
  try { invoke("log_ereignis", { text: `Ohr: ${t}` }).catch(() => {}); } catch {}
  if (typeof toast === "function") toast(t, 15000);
}, 5000);
// Mikrofon aus- und wieder eingesteckt: neu holen
function ohrMikroWeg() {
  if (!ohr.bereit) return;
  ohr.bereit = false;
  try { ohr.ctx && ohr.ctx.close(); } catch {}
  try { for (const t of ohr.stream ? ohr.stream.getTracks() : []) t.stop(); } catch {}
  ohr.mikroFehler = "Das Mikrofon ist weg (ausgesteckt oder von Windows getrennt).";
  ohr.fehler = ohr.mikroFehler;
  try { invoke("log_ereignis", { text: `Ohr: ${ohr.mikroFehler}` }).catch(() => {}); } catch {}
  ohrMikroHolen();
}

// --- Mikrofon: 16 kHz mono, in 1280er-Schritten (80 ms) ---
async function ohrMikro() {
  const wunsch = { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true };
  const stream = window.mikroHolen ? await mikroHolen(wunsch) : await navigator.mediaDevices.getUserMedia({ audio: wunsch });
  const ctx = new AudioContext({ sampleRate: 16000 });
  const src = ctx.createMediaStreamSource(stream);
  const proc = ctx.createScriptProcessor(1024, 1, 1);
  let rest = new Float32Array(0), busy = false;
  const warte = [];
  proc.onaudioprocess = (ev) => {
    const f = ev.inputBuffer.getChannelData(0);
    // Kommt überhaupt Ton an? (für die Pegelanzeige und den Hör-Test)
    { let q = 0; for (let i = 0; i < f.length; i++) q += f[i] * f[i]; const p = Math.sqrt(q / f.length);
      ohr.pegel = p > (ohr.pegel || 0) ? p : (ohr.pegel || 0) * 0.85 + p * 0.15;
      if (p > (ohr.testSpitze || 0)) ohr.testSpitze = p;
      if (p > 0.00002) ohr.tonAm = Date.now(); }
    for (const h of ohr.hoerer) { try { h(f); } catch {} }
    const all = new Float32Array(rest.length + f.length); all.set(rest); all.set(f, rest.length);
    let i = 0;
    for (; i + 1280 <= all.length; i += 1280) warte.push(all.slice(i, i + 1280));
    rest = all.slice(i);
    if (!busy) { busy = true; ohrArbeiten().finally(() => { busy = false; }); }
  };
  async function ohrArbeiten() {
    while (warte.length) {
      const c = warte.shift();
      if (warte.length > 6) warte.splice(0, warte.length - 2); // hinkt hinterher → überspringen
      await ohrSchritt(c);
    }
  }
  const stumm = ctx.createGain(); stumm.gain.value = 0;
  src.connect(proc); proc.connect(stumm); stumm.connect(ctx.destination);
  const spur = stream.getAudioTracks()[0];
  Object.assign(ohr, { stream, ctx, geraet: spur ? spur.label : "", stumm: !!(spur && spur.muted), seit: Date.now(), tonAm: 0, pegel: 0, stilleGesagt: false });
  if (spur) { spur.addEventListener("mute", () => { ohr.stumm = true; }); spur.addEventListener("unmute", () => { ohr.stumm = false; }); }
  try { invoke("log_ereignis", { text: `Ohr hört auf: ${ohr.geraet || "unbekanntes Mikrofon"}${ohr.stumm ? " (stumm gemeldet)" : ""}` }).catch(() => {}); } catch {}
  for (const t of stream.getAudioTracks()) t.addEventListener("ended", ohrMikroWeg, { once: true });
  // Läuft die Tonverarbeitung nicht von selbst an, beim ersten Klick/Tastendruck starten
  if (ctx.state !== "running") {
    ctx.resume().catch(() => {});
    const los = () => { ctx.resume().catch(() => {}); };
    window.addEventListener("pointerdown", los, { once: true });
    window.addEventListener("keydown", los, { once: true });
  }
}

// --- Ein 80-ms-Schritt: VAD + Weckwort ---
const OHR_RAW = new Float32Array(1760);
let ohrVorher = 0, ohrMel = [], ohrEmb = [], ohrVadState = new Float32Array(2 * 128), ohrVadCtx = new Float32Array(64);
async function ohrSchritt(c) {
  // Silero-VAD auf 2 × 512 (+64 Kontext)
  for (let k = 0; k + 512 <= c.length; k += 512) {
    const x = new Float32Array(576); x.set(ohrVadCtx); x.set(c.subarray(k, k + 512), 64);
    ohrVadCtx = c.slice(k + 512 - 64, k + 512);
    const r = await ohr.vadS.run({ input: new ort.Tensor("float32", x, [1, 576]), state: new ort.Tensor("float32", ohrVadState, [2, 1, 128]), sr: new ort.Tensor("int64", BigInt64Array.from([16000n]), []) });
    ohr.vad = r.output.data[0]; ohrVadState = r.stateN.data;
    if (ohr.vad > 0.5) ohr.sprichtBis = Date.now() + 250;
  }
  // Weckwort: Mel (letzte 1760 Samples als int16-Werte) → 8 neue Frames
  OHR_RAW.copyWithin(0, 1280); for (let i = 0; i < 1280; i++) OHR_RAW[480 + i] = Math.max(-1, Math.min(1, c[i])) * 32767;
  const m = await ohr.mel.run({ input: new ort.Tensor("float32", OHR_RAW, [1, 1760]) });
  const md = m.output.data; // (1,1,8,32)
  for (let f = 0; f < 8; f++) ohrMel.push(Float32Array.from(md.subarray(f * 32, f * 32 + 32), (v) => v / 10 + 2));
  if (ohrMel.length > 76) ohrMel.splice(0, ohrMel.length - 76);
  if (ohrMel.length < 76) return;
  const ein = new Float32Array(76 * 32); ohrMel.forEach((fr, i) => ein.set(fr, i * 32));
  const e = await ohr.emb.run({ input_1: new ort.Tensor("float32", ein, [1, 76, 32, 1]) });
  ohrEmb.push(Float32Array.from(e[ohr.emb.outputNames[0]].data));
  if (ohrEmb.length > 16) ohrEmb.shift();
  if (ohrEmb.length < 16) return;
  const v = new Float32Array(1536); ohrEmb.forEach((x, i) => v.set(x, i * 96));
  ohr.letztes = v;
  const netzWert = ohrNetz(v);
  const vorlage = ohr.vorlagen.length ? ohrVorlagenWert(v) : 0;
  const s = Math.max(netzWert, vorlage);
  ohr.wert = s;
  // Strenger als früher (er hatte Fehlalarme): zwei Fenster hintereinander klar über der Schwelle (mind. 0,75),
  // oder seine eigene eingelernte Aussprache. „sicher“ = sehr hoher Wert bzw. seine Vorlage → sofort grüner Ring;
  // sonst entscheidet erst die Abschrift („Nova“ wirklich gesagt?), ob Nova reagiert.
  const sw = Math.max(0.75, ohr.schwelle);
  const treffer = vorlage > 0 || (s > sw && ohrVorher > sw * 0.9);
  ohrVorher = s;
  if (treffer && Date.now() - ohr.wachAm > 1500) {
    ohr.wachAm = Date.now();
    window.dispatchEvent(new CustomEvent("nova-weckwort", { detail: { wert: s, sicher: vorlage > 0 || s > 0.97, vorlage: vorlage > 0 } }));
  }
}

function ohrNetz(v) {
  const n = ohr.netz, H = n.H; let o = n.b2[0];
  const z = new Float32Array(1536); for (let i = 0; i < 1536; i++) z[i] = (v[i] - n.mu[i]) / n.sd[i];
  for (let j = 0; j < H; j++) {
    let h = n.b1[j];
    for (let i = 0; i < 1536; i++) h += z[i] * n.W1[i * H + j];
    if (h > 0) o += h * n.W2[j];
  }
  return 1 / (1 + Math.exp(-o));
}

// Eigene Beispiele (er sagt ein paar Mal „Nova“): Ähnlichkeit der letzten ~0,5 s zu seinen Aufnahmen
function ohrVorlagenWert(v) {
  const a = v.subarray(1536 - 6 * 96); let best = 0;
  for (const t of ohr.vorlagen) {
    let d = 0, na = 0, nb = 0;
    for (let i = 0; i < a.length; i++) { d += a[i] * t[i]; na += a[i] * a[i]; nb += t[i] * t[i]; }
    best = Math.max(best, d / Math.sqrt(na * nb + 1e-9));
  }
  // Ähnlichkeit → Wert: unter der Schwelle wirkungslos, darüber sicherer Treffer
  return best >= ohr.vorlagenSchwelle ? 0.99 : 0;
}

// --- „Weckwort lernen“: er sagt 5× „Nova“, Nova merkt sich, wie es bei ihm klingt ---
async function ohrLernen(knopf) {
  if (!ohr.bereit) { toast(`Das Ohr läuft nicht: ${ohr.fehler || "lädt noch"}`, 6000); return; }
  const neu = [];
  for (let n = 1; n <= 5; n++) {
    if (knopf) knopf.textContent = `Sag jetzt „Nova“ (${n}/5) …`;
    // warten auf Sprache, dann auf ihr Ende
    const t0 = Date.now();
    while (Date.now() - t0 < 8000 && !(ohr.vad > 0.6)) await sleep(30);
    if (!(ohr.vad > 0.6)) break;
    while (ohr.vad > 0.35) await sleep(30);
    await sleep(160);
    if (ohr.letztes) neu.push(Array.from(ohr.letztes.subarray(1536 - 6 * 96)));
    await sleep(500);
  }
  if (knopf) knopf.textContent = "Weckwort lernen";
  if (neu.length < 3) { toast("Ich habe zu wenig gehört. Versuch es nochmal, etwas lauter.", 6000); return; }
  ohr.vorlagen = neu.map((a) => Float32Array.from(a));
  try { localStorage.setItem("nova-weckwort-vorlagen", JSON.stringify(neu)); } catch {}
  toast(`Danke! Ich habe ${neu.length}× gehört, wie du „Nova“ sagst.`, 6000);
}
window.ohrLernen = ohrLernen;

{
  const b = document.getElementById("btn-weckwort-lernen");
  if (b) b.onclick = () => ohrLernen(b);
  setInterval(() => {
    const el = document.getElementById("ohr-stand"); if (!el) return;
    el.textContent = ohr.bereit
      ? `Ohr: läuft lokal · Weckwort „Nova“${ohr.vorlagen.length ? ` · ${ohr.vorlagen.length} eigene Beispiele` : " · noch nicht auf dich angelernt"}`
      : ohr.fehler ? `Ohr aus: ${ohr.fehler}` : "Ohr: lädt …";
  }, 1000);
}
