// ---------------------------------------------------------------------------
// Nova als kleiner Begleiter: statt eines Fensters ein runder Kopf mit zwei Augen unten links (verschiebbar).
// Redet, hört oder denkt Nova, geht daneben eine Sprechblase mit dem Text auf. Fährt er mit der Maus drüber,
// erscheint ein kleines Menü (Sprechen, Schreiben, Kalender, Einstellungen, großes Fenster).
// Einstellungen/Karten lassen das Fenster kurz wachsen (Panel), Gehirn/Welt-Netz/Bühne groß in der Mitte;
// sind sie zu, schrumpft alles wieder zum Kopf. Die Fenstergröße setzt der Rust-Teil (begleiter.rs).
// ---------------------------------------------------------------------------
(() => {
  const body = document.body;
  const appEl = $("#app");
  const kopf = $("#eyes");
  const blase = $("#buddy-blase"), artEl = $("#bb-art"), textEl = $("#bb-text");
  const menue = $("#buddy-menue");
  const capUser = $("#caption-user"), capNova = $("#caption-nova");

  let an = false;            // Begleiter eingeschaltet
  let modus = "";            // was das Fenster gerade ist: klein | blase | panel | gross
  let hover = false, hoverAus = null;
  let schreiben = false;
  let userZeit = 0;          // wann er zuletzt etwas gesagt hat (Untertitel)
  let novaZeit = 0;
  let toastText = "", toastBis = 0;
  let inhalt = "";           // zuletzt gezeigter Blasen-Inhalt (nur neu zeichnen, wenn er sich ändert)

  // Untertitel mitlesen: wann kam der letzte Text (auch von echtzeit.js, das caption() ebenfalls nutzt)
  new MutationObserver(() => { userZeit = capUser.textContent.trim() ? Date.now() : 0; }).observe(capUser, { childList: true, characterData: true, subtree: true });
  new MutationObserver(() => { novaZeit = capNova.textContent.trim() ? Date.now() : 0; }).observe(capNova, { childList: true, characterData: true, subtree: true });

  // Hinweise (toast) landen im Begleiter in der Blase
  const toastEl = $("#toast");
  new MutationObserver(() => {
    if (toastEl.classList.contains("show") && toastEl.textContent.trim()) {
      toastText = toastEl.textContent.trim();
      toastBis = Date.now() + 5000;
    } else toastBis = 0;
  }).observe(toastEl, { attributes: true, attributeFilter: ["class"], childList: true, characterData: true, subtree: true });

  const sichtbar = (el) => el.textContent.trim() && getComputedStyle(el).opacity !== "0";

  /** Was in der Blase stehen soll: { art, text, klasse } oder null */
  function blasenInhalt() {
    const jetzt = Date.now();
    const userFrisch = userZeit && jetzt - userZeit < 6000 && sichtbar(capUser);
    const duHoerst = typeof hearing !== "undefined" && hearing;
    if (state === "speaking" || (novaZeit && sichtbar(capNova) && state !== "thinking" && !duHoerst)) {
      const t = capNova.textContent.trim();
      if (t) return { art: "Nova", text: t, klasse: "spricht" };
    }
    if (state === "thinking") return { art: "Denkt nach", text: userFrisch ? capUser.textContent.trim() : "", klasse: "denkt", punkte: true };
    // Zuhören nur zeigen, wenn er wirklich gerade spricht (Live hört dauernd mit, dann bliebe die Blase sonst ewig offen)
    if (duHoerst || (state === "listening" && (userFrisch || !window.liveHoert || !liveHoert())))
      return { art: "Hört zu", text: userFrisch ? capUser.textContent.trim() : "", klasse: "hoert", punkte: !userFrisch };
    if (toastBis > jetzt) return { art: "Hinweis", text: toastText, klasse: "hinweis" };
    return null;
  }

  function zeichneBlase() {
    const b = an ? blasenInhalt() : null;
    body.classList.toggle("bb-hoert", !!b && b.klasse === "hoert");
    const key = b ? `${b.klasse}|${b.art}|${b.text}|${b.punkte ? 1 : 0}` : "";
    if (key !== inhalt) {
      inhalt = key;
      if (b) {
        blase.className = `buddy-blase zeigen ${b.klasse}`;
        artEl.textContent = b.art;
        textEl.textContent = b.text;
        if (b.punkte) {
          const p = document.createElement("span");
          p.className = "bb-punkte";
          p.innerHTML = "<i></i><i></i><i></i>";
          textEl.append(p);
        }
      } else blase.className = "buddy-blase";
    }
    return !!b;
  }

  /** Wie viel Platz gerade gebraucht wird */
  function gewuenscht(blaseAuf) {
    const c = appEl.classList;
    if (c.contains("brain-open") || c.contains("cockpit-open") || c.contains("stage-open")) return "gross";
    if ($("#settings").classList.contains("open")) return "gross";
    if ([...$("#cards").children].some((k) => !k.classList.contains("leaving"))) return "panel";
    if ($("#pair-ask")) return "panel";
    if (blaseAuf || hover || schreiben) return "blase";
    return "klein";
  }

  function anpassen() {
    if (!an) return;
    const blaseAuf = zeichneBlase();
    const neu = gewuenscht(blaseAuf);
    body.classList.toggle("buddy", neu === "klein" || neu === "blase");
    body.classList.toggle("bb-hover", hover && (neu === "blase"));
    body.classList.toggle("bb-schreiben", schreiben && neu === "blase");
    // Kugel, Gehirn, Bühne: frei auf dem Hauptbildschirm, ohne dunklen Fensterkasten
    body.classList.toggle("bb-gross", neu === "gross");
    if (neu !== modus) {
      modus = neu;
      invoke("begleiter_modus", { modus: neu }).catch(() => {});
    }
  }

  // ---- Maus: drüberfahren = Menü, ziehen = verschieben, klicken = sprechen ----
  const imBegleiter = (el) => el && (el === kopf || menue.contains(el) || blase.contains(el) || $("#composer").contains(el));
  document.addEventListener("mousemove", (e) => {
    if (!an || !body.classList.contains("buddy")) return;
    if (imBegleiter(e.target)) {
      clearTimeout(hoverAus); hoverAus = null;
      if (!hover) { hover = true; anpassen(); }
    } else if (hover && !hoverAus) {
      hoverAus = setTimeout(() => { hover = false; hoverAus = null; anpassen(); }, 700);
    }
  });
  document.addEventListener("mouseleave", () => {
    if (!hover) return;
    clearTimeout(hoverAus);
    hoverAus = setTimeout(() => { hover = false; hoverAus = null; anpassen(); }, 500);
  });

  let druck = null;
  kopf.addEventListener("mousedown", (e) => {
    if (!body.classList.contains("buddy") || e.button !== 0) return;
    druck = { x: e.screenX, y: e.screenY, gezogen: false };
  });
  kopf.addEventListener("mousemove", (e) => {
    if (!druck || druck.gezogen) return;
    if (Math.abs(e.screenX - druck.x) + Math.abs(e.screenY - druck.y) > 4) {
      druck.gezogen = true;
      invoke("begleiter_ziehen").catch(() => {});
    }
  });
  window.addEventListener("mouseup", () => {
    if (druck && !druck.gezogen && body.classList.contains("buddy")) kopfKlick();
    druck = null;
  });
  // Nach dem Ziehen kommt unter Windows kein mouseup mehr an: beim nächsten Drücken neu anfangen
  window.addEventListener("blur", () => { druck = null; });

  function kopfKlick() {
    // Redet oder denkt Nova gerade: Klick = still. Sonst: sprechen (wie Leertaste)
    if (state === "speaking" || state === "thinking") { interruptNova(); return; }
    micBtn.click();
  }

  $("#bm-sprechen").onclick = () => micBtn.click();
  $("#bm-schreiben").onclick = () => schreibenAn();
  $("#bm-board").onclick = () => $("#btn-board").click();
  $("#bm-einstellungen").onclick = () => { hover = false; $("#btn-settings").click(); setTimeout(anpassen, 30); };
  $("#bm-gross").onclick = () => {
    invoke("begleiter_schalten", { an: false }).then(() => {
      if (settings) settings.begleiter = false;
      begleiterEinstellung(false);
    }).catch((e) => toast(String(e)));
  };

  function schreibenAn() {
    schreiben = true;
    anpassen();
    setTimeout(() => inputEl.focus(), 60);
  }
  inputEl.addEventListener("focus", () => { if (an && body.classList.contains("buddy") && !schreiben) { schreiben = true; anpassen(); } });
  inputEl.addEventListener("blur", () => { if (schreiben) setTimeout(() => { if (document.activeElement !== inputEl) { schreiben = false; anpassen(); } }, 150); });
  inputEl.addEventListener("keydown", (e) => { if (e.key === "Escape" && schreiben) { schreiben = false; inputEl.blur(); anpassen(); } });

  /** Aus Panel/Groß zurück zum Kopf: alles zumachen. Gibt true zurück, wenn der Begleiter an ist. */
  window.begleiterZurueck = () => {
    if (!an) return false;
    $("#settings").classList.remove("open");
    try { clearBoard(); } catch {}
    try { if (appEl.classList.contains("brain-open")) closeBrain(); } catch {}
    try { if (appEl.classList.contains("cockpit-open")) closeCockpit(); } catch {}
    try { if (appEl.classList.contains("stage-open")) closeStage(); } catch {}
    hover = false;
    setTimeout(anpassen, 30);
    return true;
  };

  /** Einstellungen geladen/gespeichert: Begleiter an oder aus */
  window.begleiterEinstellung = (wert) => {
    if (wert === an) return;
    an = wert;
    modus = "";
    body.classList.toggle("buddy-on", an);
    if (!an) {
      body.classList.remove("buddy", "bb-hover", "bb-schreiben", "bb-hoert");
      kopf.setAttribute("data-tauri-drag-region", "");
      $("#btn-size").title = "Wieder zum kleinen Begleiter werden";
      return;
    }
    // Ziehen macht der Begleiter selbst (Klick soll trotzdem noch sprechen)
    kopf.removeAttribute("data-tauri-drag-region");
    $("#btn-size").title = "Zurück zum kleinen Begleiter";
    anpassen();
  };

  // Alles andere (Nova fängt an zu reden, Karte kommt, Gehirn geht auf …) fängt diese kurze Runde ab
  setInterval(anpassen, 200);
  if (typeof settings !== "undefined" && settings) begleiterEinstellung(!!settings.begleiter);
  window.__begleiter = () => ({ an, modus, hover, schreiben, blase: inhalt });
})();
