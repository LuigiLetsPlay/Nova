// node brille-web/test.mjs – prüft, dass die Brille genauso rechnet wie Nova am PC.
import { schluessel, seal, open } from "./krypto.js";
import assert from "node:assert/strict";
const k = await schluessel("0123456789abcdef");
assert.equal(k.frageTopic, "novab8f81187bf69dc605f19714f9");
assert.equal(k.antwortTopic, "novab74b063c0fb08120c1b465b37");
assert.equal(k.keyHex, "62fec3caf22635bce8ece1118337ddbe6a82b8ab7d831269d982a6d6a2fad8a3");
const s = await seal(k.key, "Nova");
assert.equal(await open(k.key, s), "Nova");
assert.equal(await open((await schluessel("anders")).key, s), null);
// Fest versiegelt (dieselben Werte prüft relay.rs im Test brille_same_as_web)
assert.equal(await open(k.key, "AAECAwQFBgcICQoLFy8gyv7ryANMV5ztKWo0ahCHNzs="), "Nova");
assert.equal(await open(k.key, "25WenHReKeNp7b6ksCAt+reVbvAL6aok8iQPurNQYS8="), "Nova");
// µ-law: dieselben festen Werte wie in brille.rs (Test ulaw_hin_und_zurueck)
const { lin2ulaw, ulaw2lin, ulawEncode, ulawDecode, auf16k } = await import("./freihand.js");
assert.deepEqual([0, 1000, -1000, 32767].map(lin2ulaw), [0xff, 0xce, 0x4e, 0x80]);
for (const s of [0, 1, -1, 100, -100, 1000, -1000, 12345, -12345, 32767, -32768]) {
  assert.ok(Math.abs(ulaw2lin(lin2ulaw(s)) - s) <= Math.abs(s) / 16 + 16, `${s}`);
}
const sinus = Float32Array.from({ length: 48000 }, (_, i) => Math.sin((i * 440 * 2 * Math.PI) / 48000) * 0.4);
const klein = auf16k(sinus, 48000);
assert.equal(klein.length, 16000);
const zurueck = ulawDecode(ulawEncode(klein));
let kreuz = 0;
for (let i = 1; i < zurueck.length; i++) if (zurueck[i - 1] < 0 !== zurueck[i] < 0) kreuz++;
assert.ok(kreuz >= 860 && kreuz <= 900, `${kreuz}`);
// Große Nachrichten (ein langer Satz, ein Foto, Novas Stimme): 400 000 Zeichen müssen durch seal/open gehen.
// Früher sprengte das Verpacken ab etwa 120 000 Bytes den Aufrufstapel; die Brille zeigte dann „Kein Internet“.
const gross = "x".repeat(400000);
assert.equal(await open(k.key, await seal(k.key, gross)), gross);
const { b64: b64gross, unb64: unb64gross } = await import("./freihand.js");
const viel = Uint8Array.from({ length: 300000 }, (_, i) => i % 251);
assert.deepEqual(unb64gross(b64gross(viel)), viel);
console.log("Brille rechnet wie der PC: ok");

// Wetter: Codes und Satz für Nova
{
  const { art, inWorten } = await import("./wetter.js");
  const gleich = (a, b) => { if (a !== b) throw new Error(`Wetter: ${a} statt ${b}`); };
  gleich(art(0)[0], "klar"); gleich(art(65)[0], "regen"); gleich(art(86)[0], "schnee"); gleich(art(99)[0], "gewitter");
  const w = { ort: "Bozen", jetzt: { code: 3, grad: 4, gefuehlt: 1 }, tage: [{ name: "Heute", code: 3, hoch: 7, tief: -3, regen: null }, { name: "Morgen", code: 61, hoch: 5, tief: 0, regen: 80 }] };
  const s = inWorten(w, 1);
  if (!/Gefragt war: Morgen/.test(s) || !/Morgen: Regen, 0 bis 5 Grad, Regen 80 %/.test(s) || /null/.test(s)) throw new Error("Wetter-Satz: " + s);
  console.log("ok: Wetter");
}
