"use strict";
// ---------------------------------------------------------------------------
// Sprecher-Erkennung (wer redet?) mit einem echten neuronalen Stimm-Modell:
// CAM++ (WeSpeaker, VoxCeleb) als ONNX – dasselbe Modell, das sherpa-onnx für „speaker identification“ nutzt.
// Läuft komplett hier am PC (onnxruntime-web), nichts geht ins Internet. Ergebnis: 512 Zahlen pro Satz
// („Stimm-Abdruck“); gleiche Stimme → ähnliche Zahlen (Kosinus), egal was gesagt wird.
// Merkmale wie sherpa-onnx/Kaldi: 80 Mel-Filterbänke, 25 ms Fenster, 10 ms Schritt, Mittelwert abziehen.
// ---------------------------------------------------------------------------
const SPRECHER = { sess: null, laden: null, fehler: "" };

function sprecherLaden() {
  if (SPRECHER.sess) return Promise.resolve(SPRECHER.sess);
  if (SPRECHER.laden) return SPRECHER.laden;
  if (typeof ort === "undefined") return Promise.resolve(null);
  SPRECHER.laden = ort.InferenceSession.create("ohr/sprecher_campp.onnx", { executionProviders: ["wasm"] })
    .then((s) => (SPRECHER.sess = s))
    .catch((e) => { SPRECHER.fehler = String(e); return null; });
  return SPRECHER.laden;
}

// --- Kaldi-Fbank (snip_edges, Povey-Fenster, Pre-Emphasis 0.97, DC weg, Energie in Mel-Bänken, log) ---
const FB = (() => {
  const N = 400, NFFT = 512, BINS = 80, SR = 16000, LOW = 20, HIGH = SR / 2;
  const win = new Float64Array(N);
  for (let i = 0; i < N; i++) win[i] = Math.pow(0.5 - 0.5 * Math.cos((2 * Math.PI * i) / (N - 1)), 0.85);
  const mel = (f) => 1127 * Math.log(1 + f / 700);
  const mLow = mel(LOW), mHigh = mel(HIGH), dm = (mHigh - mLow) / (BINS + 1);
  const nb = NFFT / 2; // Kaldi nutzt die Bins 0..255 (ohne Nyquist)
  const banks = [];
  for (let b = 0; b < BINS; b++) {
    const l = mLow + b * dm, c = mLow + (b + 1) * dm, r = mLow + (b + 2) * dm;
    const w = new Float64Array(nb);
    let first = -1, last = -1;
    for (let k = 0; k < nb; k++) {
      const m = mel((SR * k) / NFFT);
      if (m > l && m < r) {
        w[k] = m <= c ? (m - l) / (c - l) : (r - m) / (r - c);
        if (first < 0) first = k;
        last = k;
      }
    }
    banks.push({ w, first, last });
  }
  // FFT (radix 2, in place)
  const rev = new Uint32Array(NFFT);
  for (let i = 0, bits = Math.log2(NFFT); i < NFFT; i++) { let x = i, y = 0; for (let b = 0; b < bits; b++) { y = (y << 1) | (x & 1); x >>= 1; } rev[i] = y; }
  const cosT = new Float64Array(NFFT / 2), sinT = new Float64Array(NFFT / 2);
  for (let i = 0; i < NFFT / 2; i++) { cosT[i] = Math.cos((2 * Math.PI * i) / NFFT); sinT[i] = -Math.sin((2 * Math.PI * i) / NFFT); }
  function fft(re, im) {
    for (let i = 0; i < NFFT; i++) { const j = rev[i]; if (j > i) { [re[i], re[j]] = [re[j], re[i]]; [im[i], im[j]] = [im[j], im[i]]; } }
    for (let size = 2; size <= NFFT; size <<= 1) {
      const half = size >> 1, step = NFFT / size;
      for (let i = 0; i < NFFT; i += size) for (let j = 0, k = 0; j < half; j++, k += step) {
        const a = i + j, b = a + half;
        const tr = re[b] * cosT[k] - im[b] * sinT[k], ti = re[b] * sinT[k] + im[b] * cosT[k];
        re[b] = re[a] - tr; im[b] = im[a] - ti; re[a] += tr; im[a] += ti;
      }
    }
  }
  const EPS = 1.1920928955078125e-07;
  return function fbank(pcm /* Int16Array oder Zahlen im int16-Bereich */) {
    const T = pcm.length < N ? 0 : 1 + Math.floor((pcm.length - N) / 160);
    const out = new Float32Array(T * BINS);
    const re = new Float64Array(NFFT), im = new Float64Array(NFFT);
    for (let t = 0; t < T; t++) {
      const o = t * 160;
      let mean = 0;
      for (let i = 0; i < N; i++) mean += pcm[o + i];
      mean /= N;
      re.fill(0); im.fill(0);
      for (let i = 0; i < N; i++) re[i] = pcm[o + i] - mean;
      for (let i = N - 1; i > 0; i--) re[i] -= 0.97 * re[i - 1];
      re[0] -= 0.97 * re[0];
      for (let i = 0; i < N; i++) re[i] *= win[i];
      fft(re, im);
      for (let b = 0; b < BINS; b++) {
        const { w, first, last } = banks[b];
        let e = 0;
        for (let k = first; k <= last; k++) e += w[k] * (re[k] * re[k] + im[k] * im[k]);
        out[t * BINS + b] = Math.log(Math.max(e, EPS));
      }
    }
    // Mittelwert je Band abziehen (wie WeSpeaker/sherpa-onnx)
    if (T) for (let b = 0; b < BINS; b++) {
      let m = 0;
      for (let t = 0; t < T; t++) m += out[t * BINS + b];
      m /= T;
      for (let t = 0; t < T; t++) out[t * BINS + b] -= m;
    }
    return { feats: out, frames: T };
  };
})();

// Stimm-Abdruck eines Satzes (16 kHz, int16). null = Modell fehlt oder Satz zu kurz (< 0,8 s).
async function sprecherAbdruck(pcm) {
  if (!pcm || pcm.length < 12800) return null;
  const s = await sprecherLaden();
  if (!s) return null;
  // höchstens 12 s (schneller, reicht völlig)
  const p = pcm.length > 192000 ? pcm.subarray(0, 192000) : pcm;
  const { feats, frames } = FB(p);
  if (frames < 50) return null;
  const r = await s.run({ feats: new ort.Tensor("float32", feats, [1, frames, 80]) });
  const e = r[s.outputNames[0]].data;
  let n = 0;
  for (let i = 0; i < e.length; i++) n += e[i] * e[i];
  n = Math.sqrt(n) || 1;
  return Array.from(e, (x) => Math.round((x / n) * 1e5) / 1e5);
}
// base64 (int16 little endian, wie blobToPcm16 liefert) → Int16Array
function pcmAusB64(b64) {
  const bin = atob(b64), u = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
  return new Int16Array(u.buffer, 0, u.length >> 1);
}
window.sprecherAbdruck = sprecherAbdruck;
window.sprecherFbank = FB;
// früh im Hintergrund laden, damit der erste Satz nicht wartet
setTimeout(() => { sprecherLaden(); }, 8000);
