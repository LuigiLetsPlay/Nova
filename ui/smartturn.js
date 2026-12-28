// ---------------------------------------------------------------------------
// Smart Turn v3.2 (Pipecat/Daily, BSD-2): erkennt am Tonfall und an der Sprechweise, ob er FERTIG ist –
// nicht nur an einer Pause. „Ich wollte, ähm …“ = noch nicht fertig, „Wie spät ist es?“ = fertig.
// Läuft lokal (onnxruntime-web), braucht ~8 MB Modell in ui/ohr/. Hört über das „Ohr“ mit (16 kHz).
// Whisper-Merkmale (80 Mel × 800 Rahmen über 8 s) wie pipecat/_whisper_features.py nachgebaut.
// ---------------------------------------------------------------------------
const smartTurn = { bereit: false, fehler: "", ring: new Float32Array(16000 * 8), pos: 0, voll: false, zuletzt: null };
window.smartTurn = smartTurn;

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
const ST_HANN = Float64Array.from({ length: ST_N }, (_, n) => 0.5 - 0.5 * Math.cos((2 * Math.PI * n) / ST_N)); // periodisch
const ST_COS = new Float64Array(ST_BINS * ST_N), ST_SIN = new Float64Array(ST_BINS * ST_N);
for (let k = 0; k < ST_BINS; k++) for (let n = 0; n < ST_N; n++) { const a = (2 * Math.PI * k * n) / ST_N; ST_COS[k * ST_N + n] = Math.cos(a); ST_SIN[k * ST_N + n] = Math.sin(a); }

// Leistungsspektrum eines Rahmens (direkte DFT mit Tabellen)
function stSpektrum(x, start, out) {
  const fr = new Float64Array(ST_N);
  for (let n = 0; n < ST_N; n++) fr[n] = x[start + n] * ST_HANN[n];
  for (let k = 0; k < ST_BINS; k++) {
    let re = 0, im = 0; const o = k * ST_N;
    for (let n = 0; n < ST_N; n++) { re += fr[n] * ST_COS[o + n]; im -= fr[n] * ST_SIN[o + n]; }
    out[k] = re * re + im * im;
  }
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
      for (let k = 0; k < ST_BINS; k++) s += ST_W[o + k] * spec[k];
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
window.stMerkmale = stMerkmale;

(async function smartTurnStart() {
  try {
    while (!window.ohr || (!ohr.bereit && !ohr.fehler)) await new Promise((r) => setTimeout(r, 300));
    if (!ohr.bereit) throw new Error("Ohr läuft nicht");
    smartTurn.sess = await ort.InferenceSession.create("ohr/smart-turn-v3.2-cpu.onnx", { executionProviders: ["wasm"] });
    ohr.hoerer.add((f) => { // Ringpuffer der letzten 8 s
      const r = smartTurn.ring;
      for (let i = 0; i < f.length; i++) { r[smartTurn.pos] = f[i]; smartTurn.pos = (smartTurn.pos + 1) % r.length; }
      if (smartTurn.pos < f.length) smartTurn.voll = true;
    });
    smartTurn.bereit = true;
    try { invoke("log_ereignis", { text: "Smart Turn bereit: Nova erkennt am Tonfall, wann du fertig bist" }).catch(() => {}); } catch {}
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
    const feats = stMerkmale(a);
    const r = await smartTurn.sess.run({ input_features: new ort.Tensor("float32", feats, [1, ST_MEL, ST_FRAMES]) });
    const p = r[smartTurn.sess.outputNames[0]].data[0];
    smartTurn.zuletzt = { p, ms: Math.round(performance.now() - t0) };
    return p;
  } catch (e) { smartTurn.fehler = String(e); return null; }
  finally { smartTurn.laeuft = false; }
}
window.smartTurnFertig = smartTurnFertig;
