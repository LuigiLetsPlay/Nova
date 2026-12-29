"use strict";
// Zeige-Fenster: durchsichtig über dem ganzen Bildschirm. Nova markiert eine Stelle mit einem Ring („hier klicken“)
// oder malt Striche darüber (Pfeil, Kreis, Skizze). Nichts davon klickt irgendwo.
// x und y kommen als 0–1000 (links/oben bis rechts/unten).
(function () {
  const ring = document.getElementById("ring"), text = document.getElementById("text");
  let aus = 0;
  const bild = document.getElementById("bild");
  // Striche (jeweils Punkte 0–1000) über den Bildschirm malen: Sie zeichnen sich flüssig von selbst
  function malen(striche) {
    const B = window.innerWidth, H = window.innerHeight;
    bild.setAttribute("viewBox", `0 0 ${B} ${H}`);
    bild.textContent = "";
    let warte = 0;
    for (const s of striche) {
      const pts = (s || []).map((p) => `${(Math.max(0, Math.min(1000, +p[0] || 0)) / 1000 * B).toFixed(1)},${(Math.max(0, Math.min(1000, +p[1] || 0)) / 1000 * H).toFixed(1)}`);
      if (pts.length < 2) continue;
      const l = document.createElementNS("http://www.w3.org/2000/svg", "polyline");
      l.setAttribute("points", pts.join(" "));
      bild.append(l);
      const lang = l.getTotalLength ? l.getTotalLength() : 1000;
      const dauer = Math.max(0.12, Math.min(0.7, lang / 2200));
      l.style.strokeDasharray = lang; l.style.strokeDashoffset = lang;
      l.style.transition = `stroke-dashoffset ${dauer}s linear ${warte}s`;
      warte += dauer + 0.04;
    }
    bild.classList.add("an");
    // erst im nächsten Bild auslösen, sonst gibt es keinen Übergang
    requestAnimationFrame(() => requestAnimationFrame(() => { for (const l of bild.children) l.style.strokeDashoffset = 0; }));
  }
  function zeigen(d) {
    const striche = Array.isArray(d.striche) ? d.striche : [];
    if (striche.length) malen(striche); else { bild.classList.remove("an"); bild.textContent = ""; }
    // Ohne eigene Stelle (nur gemalt) steht der Text beim ersten Punkt, ohne Ring
    const nurGemalt = striche.length && !(+d.x >= 0 && +d.y >= 0);
    const erster = nurGemalt ? striche[0][0] : null;
    const x = Math.max(0, Math.min(1000, +(erster ? erster[0] : d.x) || 0)) / 1000 * window.innerWidth;
    const y = Math.max(0, Math.min(1000, +(erster ? erster[1] : d.y) || 0)) / 1000 * window.innerHeight;
    ring.style.left = `${x}px`; ring.style.top = `${y}px`;
    ring.classList.toggle("an", !nurGemalt);
    const t = String(d.text || "").slice(0, 80);
    text.textContent = t;
    text.classList.toggle("an", !!t);
    if (t) {
      // Beschriftung neben den Ring, aber im Bild bleiben
      const b = text.offsetWidth, h = text.offsetHeight;
      text.style.left = `${Math.max(8, Math.min(window.innerWidth - b - 8, x + 44))}px`;
      text.style.top = `${Math.max(8, Math.min(window.innerHeight - h - 8, y - h / 2))}px`;
    }
    clearTimeout(aus);
    aus = setTimeout(() => { ring.classList.remove("an"); text.classList.remove("an"); bild.classList.remove("an"); }, striche.length ? 19000 : 7000);
  }
  window.__zeigen = zeigen;
  const t = window.__TAURI__;
  if (t && t.event) t.event.listen("zeiger", (e) => zeigen(e.payload || {}));
})();
