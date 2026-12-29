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
Prüfen: `python3 docs/befehle_pruefen.py` listet, was fehlt. Stand: alle 91 Befehle sind da.

Bewusst nur mit ehrlicher Meldung: `brille_zugang` (Brillen-Brücke fehlt noch), `bruecke_einrichten` (nicht mehr nötig,
das Cockpit läuft in Nova).

## Wo was liegt (neu gebaut)
| Bereich | Kern (`crates/nova-core/src`) | App (`src-tauri/src`) |
|---|---|---|
| Hintergrund-Aufträge bei Leerlauf | `tools/auftraege.rs`, `brain.rs` (hintergrund_auftrag) | `leerlauf.rs` |
| Schneller Weg ohne KI-Runde | `programme.rs` | `schnell.rs` |
| Programme im Hintergrund bedienen | `tools/desktop.rs` (agent-desktop) | `schnell.rs` (exe ablegen, musik_direkt) |
| Zustand, Selbsttest, Verbrauch | `nutzung.rs`, `freellm.rs`, `voice.rs` (stand) | `stand.rs` |
| Laufwerke, Ordner, Papierkorb | `dateien.rs`, `tools/dateien.rs` | `laufwerk.rs` |
| Karte und Welt | `welt.rs`, `tools/welt.rs` | `welt.rs` |
| Twitch | `tools/chatwache.rs` (Logik), `tools/twitch.rs` (Netz) | `stream.rs` |
| Finanz-Cockpit | `cockpit.rs`, `tools/finanzen.rs` | `finanz.rs` |
| Hände: Live steuert den PC direkt (0.61) | `hand.rs` (Schritte, Grenzen) | `hand.rs`, `computer.rs` (leicht_beginnen), `mikro.rs`; UI: `echtzeit.js` (HAND_*), `zeiger.html` |
| Mikrofon: Freigabe, Auswahl, Hör-Test (0.61.1) | – | `mikro.rs` (WebView2-Freigabe); Oberfläche `ui/mikro.js` (Gerät wählen, Pegel, Hör-Test mit Bericht) |
| Stimme | `voice.rs` (Fish Audio), `voiceprint.rs` (Fingerabdruck) | `main.rs` (voice_check, voice_enroll) |

Jede Datenquelle hat eine reine `parse_…`-Funktion mit Test. Grundsatz überall: Kommt nichts an oder fehlt ein Recht,
gibt es eine ehrliche Meldung – nie erfundene Daten und nie „erledigt“, wenn es nicht erledigt ist.

## Was vom alten Kern noch fehlt
- lernen (Arbeitsweisen, nächtlicher „Traum“, Verbesserungsvorschläge), sinn (semantische Erinnerung),
  geheim (Schwärzen von Passwörtern im Gedächtnis), Werkzeug-Vorauswahl für freie KIs
- clipschnitt (TikTok-Schnitt nach „Clip das“), vorlage_laden, bericht/Lagebericht, claudechats
- pcdoktor, Virenwächter-Extras, werkstatt, spielpilot
- Brillen-Brücke und der /finanzen-Zugang im Handy-Link
- Android-App: Quellcode nach 0.27.x fehlt ebenfalls (nur APKs)

## Hände (0.61): so läuft ein Schritt
Live-Modell ruft `pc_klick`/`pc_tippen`/… auf → `echtzeit.js` (`liveHand`) → Befehl `hand` → `nova_core::hand::plan`
(0–1000-Raster → Bildpunkte, Prüfungen) → Treiber (`computer::Control`) → Foto → Bild als `realtimeInput.video` +
kurzer Text als `toolResponse` zurück. Keine zweite KI. Lehnt Google die Werkzeuge ab, verbindet `LIVE_VERSUCHE`
dieselbe Einrichtung ohne Hände. Grenzen: Esc/Stopp, eigene Mausbewegung, Spiel-Sperre, 40 Schritte pro Wunsch,
keine gespeicherten Schlüssel tippen, nur http/https/ms-settings-Adressen. Rückfrage vor Senden/Löschen/Kaufen steht
nur in der Anweisung an das Modell (keine harte Sperre).

## Nicht getestet
Nichts lief bisher auf echtem Windows oder gegen die echten Dienste (Twitch, open-meteo, adsb.lol, Fish Audio,
aisstream, Google) – der Bau-Rechner erreicht sie nicht. Getestet sind: die Logik (Rust-Tests), der Windows-Build
und die Oberfläche mit nachgestelltem Kern (keine Skriptfehler beim Start, lokale Befehle laufen).
