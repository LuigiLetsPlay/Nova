# Neuaufbau des Kerns (ab 28.12.2026)

Der Rust-Quellcode von 0.28 bis 0.58.9 ist verloren (nie gepusht). Erhalten: Kern 0.27.2 (dieses Repo) und die
komplette Oberfläche 0.58.9 (`ui/`, aus dem Installer zurückgeholt). Ziel: Der Kern kann wieder alles, was die
Oberfläche 0.58.9 aufruft, aufgeräumt neu geschrieben – plus Hintergrund-Aufträge und Skydive-Tempo.

**Regel: jeden Commit sofort pushen.**

Spezifikation für alles Fehlende: die Oberfläche (`ui/*.js` zeigt Befehle, Parameter und erwartete Antworten) und
die Texte im alten Programm (`strings nova.exe`: Werkzeug-Beschreibungen, Prompts).

## Daten bleiben
- `nova.db`: Schema unverändert; 0.58.9 hatte zusätzlich `sinn_vektoren (art, ref, vec BLOB)` – stört nicht.
- `settings.json`: unbekannte Felder bleiben erhalten (`Settings::extra`), Geheimnisse maskiert.
- `nutzung.json` (Verbrauchszähler), `faehigkeiten/`, `gelernt/`, `anleitungen/`, `oberflaeche/` im Datenordner.

## Befehle, die die Oberfläche aufruft
Prüfen: `python3 docs/befehle_pruefen.py` listet, was noch fehlt.

Erledigt (neu): programm_oeffnen, medientaste, schnellbefehl, log_ereignis, ki_protokoll

Offen:
- Zustand: brain_overview (um anbieter/freellm/claude/chatgpt erweitern), ki_nutzung, stimmen_stand, selbsttest,
  feedback, freellm_starten, person_vergessen
- Live-Gespräch: echtzeit_zugang, echtzeit_merken, karten_zugang, brille_zugang
- Stream: twitch_verbinden, twitch_pruefen, clip + Werkzeuge chat_nachricht_loeschen, chat_anpinnen,
  chat_moderieren, stream_chat_lesen, chat_wache, stream_vertretung
- Finanzen: cockpit_oeffnen/lesen/schreiben/ki/bild/auswertung/uebernehmen, finanzen_ansicht, bruecke_einrichten
- Welt/Karte: flugzeuge, schiffe, satelliten, raketen, flug_track, route, ort_finden, wetter_karte, wetter(ort)
- Laufwerke: laufwerke, laufwerk_inhalt, ordner_groessen, in_papierkorb
- Musik: musik_direkt

## Werkzeuge/Module des alten Kerns, die fehlen
geheim (Schwärzen), nutzung (Zähler), sinn (semantische Erinnerung), lernen (Arbeitsweisen, Traum), desktop
(agent-desktop: desktop_sehen/desktop_bedienen), dateien, pcdoktor, virenwaechter, werkstatt, bericht, chatwache,
claudechats, clipschnitt, finanzen, cockpit, spielpilot/pilot, Stimmen Fish Audio + Google, Sprecher-Erkennung
(voice_check mit `emb`).

## Neu in diesem Kern
- `tools/auftraege.rs` + `src-tauri/leerlauf.rs`: Hintergrund-Aufträge bei Leerlauf
- `programme.rs` + `src-tauri/schnell.rs`: schneller Weg ohne KI-Runde
