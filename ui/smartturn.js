// ---------------------------------------------------------------------------
// Smart Turn v3.2 (Pipecat/Daily, BSD-2): erkennt am Tonfall und an der Sprechweise, ob er FERTIG ist –
// nicht nur an einer Pause. „Ich wollte, ähm …“ = noch nicht fertig, „Wie spät ist es?“ = fertig.
// Läuft lokal (onnxruntime-web), braucht ~8 MB Modell in ui/ohr/. Hört über das „Ohr“ mit (16 kHz).
// Whisper-Merkmale (80 Mel × 800 Rahmen über 8 s) wie pipecat/_whisper_features.py nachgebaut.
// ---------------------------------------------------------------------------
// Seit 0.67.11 rechnet Smart Turn in einem eigenen Arbeiter (Web Worker): Die Prüfung dauert 0,1–0,25 s und hat
// vorher genau in dem Moment die Seite angehalten, in dem Nova entscheiden muss, ob er fertig ist. Diese Datei ist
// deshalb beides: das Skript der Seite und (mit `new Worker("smartturn.js")`) das Skript des Arbeiters.
const ST_SEITE = typeof window !== "undefined";
const smartTurn = { bereit: false, fehler: "", ring: new Float32Array(16000 * 8), pos: 0, voll: false, zuletzt: null };
if (ST_SEITE) window.smartTurn = smartTurn;

const ST_N = 400, ST_HOP = 160, ST_MEL = 80, ST_LEN = 128000, ST_FRAMES = 800, ST_BINS = 201;

// Slaney-Mel-Filterbank (wie transformers / librosa, norm="slaney")
function stMelFilter() {
  const h2m = (f) => (f >= 1000 ? 15 + Math.log(f / 1000) * (27 / Math.log(6.4)) : (3 * f) / 200);
  const m2h = (m) => (m >= 15 ? 1000 * Math.exp((Math.log(6.4) / 27) * (m - 15)) : (200 * m) / 3);
  const mMin = h2m(0), mMax = h2m(8000);
  const ff = new Float64Array(ST_MEL + 2);
  for (let i = 0; i < ST_MEL + 2; i++) ff[i] = m2h(mMin + ((mMax - mMin) * i) / (ST_MEL + 1));
  const fft = new Float64Array(ST_BINS);
  for (let k = 0; k < ST_BINS; k++) fft[k] = (8000 * k) / (ST_BINS - 1);
  const W = new Float64Array(ST_MEL * ST_BINS); // [mel][bin]
  for (let m = 0; m < ST_MEL; m++) {
    const enorm = 2 / (ff[m + 2] - ff[m]);
    for (let k = 0; k < ST_BINS; k++) {
      const down = -(ff[m] - fft[k]) / (ff[m + 1] - ff[m]);
      const up = (ff[m + 2] - fft[k]) / (ff[m + 2] - ff[m + 1]);
      W[m * ST_BINS + k] = Math.max(0, Math.min(down, up)) * enorm;
    }
  }
  return W;
}
const ST_W = stMelFilter();
// Von wo bis wo jedes Mel-Dreieck überhaupt Werte hat
const ST_VON = new Int32Array(ST_MEL), ST_BIS = new Int32Array(ST_MEL);
for (let m = 0; m < ST_MEL; m++) {
  let a = ST_BINS, b = 0;
  for (let k = 0; k < ST_BINS; k++) if (ST_W[m * ST_BINS + k] !== 0) { if (k < a) a = k; b = k + 1; }
  ST_VON[m] = Math.min(a, b); ST_BIS[m] = b;
}
const ST_HANN = Float64Array.from({ length: ST_N }, (_, n) => 0.5 - 0.5 * Math.cos((2 * Math.PI * n) / ST_N)); // periodisch
// Leistungsspektrum eines Rahmens. 400 = 2·2·2·2·5·5: gemischte schnelle Fourier-Transformation (genau dasselbe
// Ergebnis wie die direkte Summe, aber rund zehnmal weniger Rechnerei – 800 Rahmen je Prüfung).
const ST_FAKTOREN = [5, 5, 2, 2, 2, 2];
const ST_WC = new Float64Array(ST_N), ST_WS = new Float64Array(ST_N);
for (let k = 0; k < ST_N; k++) { const a = (2 * Math.PI * k) / ST_N; ST_WC[k] = Math.cos(a); ST_WS[k] = -Math.sin(a); }
// Eingabe in der Reihenfolge, in der die Stufen sie brauchen (Ziffern-Umkehr für gemischte Basen)
const ST_ORDNUNG = (() => {
  let idx = [0];
  // von der letzten Stufe (kleinste Teilfolge) zur ersten: jede Stufe teilt nach ihrem Faktor auf
  let n = 1;
  for (let s = ST_FAKTOREN.length - 1; s >= 0; s--) {
    const p = ST_FAKTOREN[s], neu = new Array(n * p);
    // Teilfolge j der Länge n: Elemente j, j+p, j+2p, … der Folge der Länge n·p
    for (let j = 0; j < p; j++) for (let i = 0; i < n; i++) neu[j * n + i] = idx[i] * p + j;
    idx = neu; n *= p;
  }
  return Int32Array.from(idx);
})();
const ST_RE = new Float64Array(ST_N), ST_IM = new Float64Array(ST_N), ST_TR = new Float64Array(ST_N), ST_TI = new Float64Array(ST_N);
const ST_FR = new Float64Array(ST_N);
function stSpektrum(x, start, out) {
  for (let n = 0; n < ST_N; n++) ST_FR[n] = x[start + n] * ST_HANN[n];
  for (let i = 0; i < ST_N; i++) { ST_RE[i] = ST_FR[ST_ORDNUNG[i]]; ST_IM[i] = 0; }
  // Stufen von klein nach groß: je p Teil-Ergebnisse der Länge m zu einem der Länge m·p zusammensetzen
  let m = 1;
  for (let s = ST_FAKTOREN.length - 1; s >= 0; s--) {
    const p = ST_FAKTOREN[s], M = m * p, schritt = ST_N / M;
    for (let b = 0; b < ST_N; b += M) {
      for (let k = 0; k < M; k++) {
        let re = 0, im = 0; const km = k % m;
        for (let j = 0; j < p; j++) {
          const w = ((j * k) % M) * schritt, c = ST_WC[w], si = ST_WS[w], o = b + j * m + km;
          re += ST_RE[o] * c - ST_IM[o] * si; im += ST_RE[o] * si + ST_IM[o] * c;
        }
        ST_TR[b + k] = re; ST_TI[b + k] = im;
      }
    }
    ST_RE.set(ST_TR); ST_IM.set(ST_TI);
    m = M;
  }
  for (let k = 0; k < ST_BINS; k++) out[k] = ST_RE[k] * ST_RE[k] + ST_IM[k] * ST_IM[k];
}

/** 8 s Ton (links mit Nullen aufgefüllt) → Float32Array(80*800) */
function stMerkmale(audio) {
  const x = new Float32Array(ST_LEN);
  if (audio.length >= ST_LEN) x.set(audio.subarray(audio.length - ST_LEN));
  else x.set(audio, ST_LEN - audio.length);
  // Normalisieren (Mittelwert 0, Varianz 1) – in float32 wie das Original
  let mean = 0; for (let i = 0; i < ST_LEN; i++) mean += x[i]; mean /= ST_LEN;
  let v = 0; for (let i = 0; i < ST_LEN; i++) { const d = x[i] - mean; v += d * d; } v /= ST_LEN;
  const sd = Math.sqrt(v + 1e-7);
  const pad = ST_N / 2, P = new Float64Array(ST_LEN + 2 * pad);
  for (let i = 0; i < ST_LEN; i++) P[pad + i] = (x[i] - mean) / sd;
  for (let i = 0; i < pad; i++) { P[pad - 1 - i] = P[pad + 1 + i]; P[pad + ST_LEN + i] = P[pad + ST_LEN - 2 - i]; } // reflect
  // Rahmen, die nur aus dem (konstanten) Auffüllwert bestehen, haben alle dasselbe Spektrum → einmal rechnen
  const erstesEcht = ST_LEN - Math.min(audio.length, ST_LEN);
  const konstBis = Math.max(0, Math.floor((erstesEcht + pad - ST_N) / ST_HOP)); // Rahmen < konstBis sind konstant
  const logm = new Float64Array(ST_MEL * ST_FRAMES);
  const spec = new Float64Array(ST_BINS), konstMel = new Float64Array(ST_MEL);
  let konstFertig = false, maxv = -Infinity;
  for (let f = 0; f < ST_FRAMES; f++) {
    const kon = f < konstBis && f > 0; // Rahmen 0 hat Reflexion am Rand – konstant ist es trotzdem, wenn erstesEcht groß
    if (kon && konstFertig) { for (let m = 0; m < ST_MEL; m++) { logm[m * ST_FRAMES + f] = konstMel[m]; } continue; }
    stSpektrum(P, f * ST_HOP, spec);
    for (let m = 0; m < ST_MEL; m++) {
      let s = 0; const o = m * ST_BINS;
      for (let k = ST_VON[m]; k < ST_BIS[m]; k++) s += ST_W[o + k] * spec[k];
      const l = Math.log10(Math.max(1e-10, s));
      logm[m * ST_FRAMES + f] = l;
      if (kon) konstMel[m] = l;
    }
    if (kon) konstFertig = true;
  }
  for (let i = 0; i < logm.length; i++) if (logm[i] > maxv) maxv = logm[i];
  const out = new Float32Array(ST_MEL * ST_FRAMES);
  for (let i = 0; i < out.length; i++) out[i] = (Math.max(logm[i], maxv - 8) + 4) / 4;
  return out;
}
if (ST_SEITE) window.stMerkmale = stMerkmale;

// --- Im Arbeiter: Netz laden, auf Anfragen warten --------------------------------------------------------------------
if (!ST_SEITE) {
  let sitzung = null;
  const bereit = (async () => {
    importScripts("vendor/ort/ort.wasm.min.js");
    ort.env.wasm.numThreads = 1;
    ort.env.wasm.wasmPaths = new URL("vendor/ort/", self.location.href).href;
    sitzung = await ort.InferenceSession.create(new URL("ohr/smart-turn-v3.2-cpu.onnx", self.location.href).href, { executionProviders: ["wasm"] });
  })();
  bereit.then(() => self.postMessage({ bereit: true }), (e) => self.postMessage({ fehler: String((e && e.message) || e) }));
  self.onmessage = async (ev) => {
    const { nr, ton } = ev.data || {};
    try {
      await bereit;
      const t0 = performance.now();
      const feats = stMerkmale(ton);
      const r = await sitzung.run({ input_features: new ort.Tensor("float32", feats, [1, ST_MEL, ST_FRAMES]) });
      self.postMessage({ nr, p: r[sitzung.outputNames[0]].data[0], ms: Math.round(performance.now() - t0) });
    } catch (e) { self.postMessage({ nr, fehler: String((e && e.message) || e) }); }
  };
}

// --- In der Seite: Ringpuffer füllen, Arbeiter starten (geht das nicht, rechnet die Seite selbst wie bisher) ----------
if (ST_SEITE) (async function smartTurnStart() {
  try {
    while (!window.ohr || (!ohr.bereit && !ohr.fehler)) await new Promise((r) => setTimeout(r, 300));
    if (!ohr.bereit) throw new Error("Ohr läuft nicht");
    smartTurn.offen = new Map(); smartTurn.nr = 0;
    const eigener = await new Promise((fertig) => {
      let w = null;
      const aus = (grund) => { try { w && w.terminate(); } catch {} smartTurn.arbeiterFehler = String(grund || ""); fertig(null); };
      const uhr = setTimeout(() => aus("Arbeiter meldet sich nicht"), 20000);
      try {
        w = new Worker("smartturn.js");
        w.onerror = (e) => { clearTimeout(uhr); aus((e && e.message) || "Arbeiter startet nicht"); };
        w.onmessage = (ev) => {
          const d = ev.data || {};
          if (d.bereit) { clearTimeout(uhr); fertig(w); return; }
          if (d.fehler && d.nr == null) { clearTimeout(uhr); aus(d.fehler); return; }
          const warten = smartTurn.offen.get(d.nr);
          if (warten) { smartTurn.offen.delete(d.nr); warten(d); }
        };
      } catch (e) { clearTimeout(uhr); aus(e && e.message); }
    });
    if (eigener) smartTurn.arbeiter = eigener;
    else smartTurn.sess = await ort.InferenceSession.create("ohr/smart-turn-v3.2-cpu.onnx", { executionProviders: ["wasm"] });
    ohr.hoerer.add((f) => { // Ringpuffer der letzten 8 s
      const r = smartTurn.ring;
      for (let i = 0; i < f.length; i++) { r[smartTurn.pos] = f[i]; smartTurn.pos = (smartTurn.pos + 1) % r.length; }
      if (smartTurn.pos < f.length) smartTurn.voll = true;
    });
    smartTurn.bereit = true;
    try { invoke("log_ereignis", { text: `Smart Turn bereit: Nova erkennt am Tonfall, wann du fertig bist${eigener ? " (rechnet nebenher, hält nichts auf)" : ` (rechnet in der Seite: ${smartTurn.arbeiterFehler || "kein Arbeiter"})`}` }).catch(() => {}); } catch {}
  } catch (e) {
    smartTurn.fehler = String(e && e.message || e);
    console.warn("Smart Turn:", smartTurn.fehler);
  }
})();

/** Die letzten `ms` Millisekunden aus dem Ringpuffer */
function stLetzte(ms) {
  const n = Math.min(Math.round((ms / 1000) * 16000), smartTurn.voll ? smartTurn.ring.length : smartTurn.pos);
  const out = new Float32Array(n), r = smartTurn.ring;
  for (let i = 0; i < n; i++) out[i] = r[(smartTurn.pos - n + i + r.length) % r.length];
  return out;
}

/** Wahrscheinlichkeit, dass er fertig ist (0..1) für das, was er seit `seitMs` gesagt hat. null = geht gerade nicht. */
async function smartTurnFertig(seitMs = 8000) {
  if (!smartTurn.bereit || smartTurn.laeuft) return null;
  smartTurn.laeuft = true;
  try {
    const t0 = performance.now();
    const a = stLetzte(Math.min(8000, Math.max(800, seitMs)));
    let p = null;
    if (smartTurn.arbeiter) {
      const nr = ++smartTurn.nr;
      const d = await new Promise((fertig) => {
        smartTurn.offen.set(nr, fertig);
        // Antwortet der Arbeiter nicht, nicht ewig warten (dann gilt die feste Pause)
        setTimeout(() => { if (smartTurn.offen.delete(nr)) fertig({ fehler: "keine Antwort" }); }, 3000);
        smartTurn.arbeiter.postMessage({ nr, ton: a }, [a.buffer]);
      });
      if (d.fehler) { smartTurn.fehler = d.fehler; return null; }
      p = d.p;
    } else {
      const feats = stMerkmale(a);
      const r = await smartTurn.sess.run({ input_features: new ort.Tensor("float32", feats, [1, ST_MEL, ST_FRAMES]) });
      p = r[smartTurn.sess.outputNames[0]].data[0];
    }
    smartTurn.zuletzt = { p, ms: Math.round(performance.now() - t0) };
    return p;
  } catch (e) { smartTurn.fehler = String(e); return null; }
  finally { smartTurn.laeuft = false; }
}
if (ST_SEITE) window.smartTurnFertig = smartTurnFertig;
