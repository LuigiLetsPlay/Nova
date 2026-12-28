"use strict";
// Zeige-Fenster: durchsichtig über dem ganzen Bildschirm. Nova markiert eine Stelle mit einem Ring („hier klicken“).
// x und y kommen als 0–1000 (links/oben bis rechts/unten).
(function () {
  const ring = document.getElementById("ring"), text = document.getElementById("text");
  let aus = 0;
  function zeigen(d) {
    const x = Math.max(0, Math.min(1000, +d.x || 0)) / 1000 * window.innerWidth;
    const y = Math.max(0, Math.min(1000, +d.y || 0)) / 1000 * window.innerHeight;
    ring.style.left = `${x}px`; ring.style.top = `${y}px`;
    ring.classList.add("an");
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
    aus = setTimeout(() => { ring.classList.remove("an"); text.classList.remove("an"); }, 7000);
  }
  window.__zeigen = zeigen;
  const t = window.__TAURI__;
  if (t && t.event) t.event.listen("zeiger", (e) => zeigen(e.payload || {}));
})();
