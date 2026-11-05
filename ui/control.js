"use strict";
// Stopp-Leiste: sichtbar, solange Nova Maus und Tastatur bedient.
document.getElementById("stop").addEventListener("click", () => window.__TAURI__.core.invoke("stop_nova"));
