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
console.log("Brille rechnet wie der PC: ok");
