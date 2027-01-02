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

Bewusst nur mit ehrlicher Meldung: `bruecke_einrichten` (nicht mehr nötig,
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
- der /finanzen-Zugang im Handy-Link
- Android-App: Quellcode nach 0.27.x fehlt ebenfalls (nur APKs)

## Hände (0.61/0.62): so läuft ein Schritt
Live-Modell ruft `pc_klick`/`pc_tippen`/… auf → `echtzeit.js` (`liveHand`) → Befehl `hand` → `nova_core::hand::plan`
(0–1000-Raster → Bildpunkte, Prüfungen) → Treiber (`computer::Control`) → Foto → Bild als `realtimeInput.video` +
kurzer Text als `toolResponse` zurück. Keine zweite KI. Lehnt Google die Werkzeuge ab, verbindet `LIVE_VERSUCHE`
dieselbe Einrichtung ohne Hände. Grenzen: Esc/Stopp, eigene Mausbewegung, 80 Schritte pro Wunsch,
keine gespeicherten Schlüssel tippen, nur http/https/ms-settings-Adressen. Rückfrage vor Senden/Löschen/Kaufen steht
nur in der Anweisung an das Modell (keine harte Sperre).

Seit 0.62:
- Die Spiel-Sperre (`hintergrund::mouse_blocked`) gilt für die Hand NICHT mehr (`Control.spiel_egal`): Der Schritt
  kommt aus seinem gesprochenen Befehl. Für Gehirn und Hintergrund-Aufträge bleibt sie. Ein maximiertes Fenster mit
  Titelleiste zählt nicht mehr als Spiel (das traf auf Bildschirmen ohne Taskleiste jedes maximierte Programm).
- `pc_fenster` → `desktop::fenster_tun`: Fenster ohne Maus auf einen Bildschirm legen, groß/klein, vorne, schließen;
  prüft danach, ob es wirklich dort liegt. Bildschirm-Worte (haupt, zweit, links, mitte, rechts, hochformat, Nummer)
  löst `hand::bildschirm_finden` auf. Derselbe Weg ohne KI: `fensterWunsch()` in `ui/app.js` → Befehl `fenster_setzen`.
- `pc_zeichnen` (Treiber-Aktion `draw`: mehrere Striche in einem Zug), `pc_folge` (bis 16 Schritte ohne KI-Runde
  dazwischen), `pc_zeigen` mit `striche` (malt nur über den Bildschirm, `ui/zeiger.js`).
- Zeiger gleitet (`hand::gleitweg`, Einstellung `hand_tempo`: langsam | normal | schnell). Das Gehirn springt weiter.
- 0.62.1: Absolute Mausbewegung nicht mehr über enigo (rechnet nur für den Hauptbildschirm um, ohne
  `MOUSEEVENTF_VIRTUALDESK`: Auf Nebenbildschirmen kam der Zeiger nie an), sondern `computer::imp::maus_setzen`
  (`hand::maus_norm` über den ganzen Schreibtisch) + `maus_genau` (liest die Zeiger-Lage zurück, sonst Fehler).
  `draw` vergleicht ein Foto vorher/nachher im Bereich der Striche (`hand::gezeichnet_sichtbar`) und meldet
  „NICHT FERTIG“, wenn nichts aufs Blatt kam. `pc_oeffnen` holt ein schon offenes Programm nach vorne
  (`desktop::schon_offen`), statt ein zweites zu starten.
- 0.63: (1) Keine Dauer-Sperre mehr „er hat die Maus bewegt“: `Hand::warte_auf_ruhige_maus` misst, ob er sie GERADE
  bewegt, wartet bis sie 0,3 s ruhig ist (höchstens 4 s) und macht weiter. Stopp (Esc/Knopf/„Nova stopp“) gilt für den
  Wunsch, heilt nach 20 s von selbst; `echtzeit.js` setzt `handNeu` auch am Ende jeder Antwort (die Abschrift seines
  Satzes kommt manchmal erst nach dem Werkzeug-Aufruf an) und fasst 6 s nach einem Stopp nichts an.
  (2) Fokus-Bild: `hand::ausschnitt` → `Control.ausschnitt`: Das Modell bekommt das vordere Fenster herangeholt
  (`ScreenMap::ausschnitt`, bis 2x vergrößert); 0–1000 gilt für dieses Bild. `pc_schauen ganz=true` = ganzer Bildschirm.
  (3) Jede Rückmeldung enthält die Bedienelemente des vorderen Fensters mit Mitte im Bild
  (`hintergrund::elemente_mit_lage`, 300 ms Zeitgrenze, `hand::elemente_zeilen`). `pc_element` klickt mit der echten
  Maus, wenn sich das Element nicht per UI Automation drücken lässt.
  (4) `pc_fenster` kleiner/groesser/normal (+ bereich als Seite), `pc_medien`, lokale Sätze „mach Spotify kleiner“
  (`fensterAktion`). (5) Nachfragen ohne „Nova“ gelten 45 s nach PC-Arbeit (`liveAmPc`). (6) Kein festes Beispielhaus
  mehr in `pc_zeichnen` (das Modell hat es jedes Mal kopiert).
- 0.64: Skydives Seite gelesen (29.12.): Tempo kommt vom LIVE-VIDEO statt Foto-Klick-Foto; GPT-6.1 Terra per API wäre
  das alte, langsame Verfahren. Google Live nimmt höchstens 1 Bild/Sekunde (Doku) und hat einen bekannten 1011-Abbruch
  bei Ton+Bild. Darum: `liveBlickAn` (echtzeit.js) schickt 20 s nach jedem Hand-Schritt jede Sekunde ein Zwischenbild
  (`hand_blick`, nur wenn sich der Fingerabdruck ändert, gleicher Ausschnitt). Bricht die Verbindung dabei ab →
  `live.ohneBlick`, bei 1011 wird der Gesprächsstand verworfen. Bedenkzeit: vor Klick/`pc_element`/Entf auf etwas
  Endgültiges (`hand::heikel`, Name per UI Automation `element_bei`) 2,5 s Einblendung, Esc bricht ab; dafür fragt das
  Modell bei klar befohlenem Senden/Löschen nicht mehr nach (Kaufen weiter nur nach „ja“). Protokoll: „Hand: … · ms“
  und am Ende „Hand: N Schritte – Nova am PC x s, Google hat dazwischen y s überlegt“ → zeigt, wo die Zeit bleibt.
- 0.65 („Denkpause kürzen“, 29.12.): (1) Modell: `gemini-3.1-flash-live-preview` ist laut Google „legacy“. Neu zuerst
  `gemini-4-live` (LIVE_NEU; Free Tier, Fast-Modus = `thinking_level` weglassen, laut Google >3x schnellere erste
  Reaktion als 3.8 Live). `LIVE_VERSUCHE` = erst alle Einrichtungen MIT Händen, dann ohne. Probezeit: zweimal Abbruch
  <20 s nach Verbinden, zweimal sicheres „Nova“ ohne Abschrift → `liveNeuAus` (24 h Pause); Smart Turn ohne Antwort →
  nur dort auf Google-Pausenerkennung. Ablehnungsgrund steht im Protokoll („… nicht angenommen: …“). Umschalter:
  Einstellungen → Stimme & Zuhören → Live-Modell (`nova-live-modell`). NICHT gegen das echte Modell getestet.
  (2) Novas eigene Zeit: `Hand.gemerkt` hält die zuletzt gezeigte Elementliste; `element_druecken` klickt daraus direkt
  die Mitte an (vorher prüft `element_bei`, ob dort noch dasselbe steht), sonst frisch lesen, zuletzt der alte
  UIA-Weg. Liste und Foto entstehen gleichzeitig (Faden), feste Pausen gekürzt. Nicht gefundenes Element = normale
  Antwort mit frischer Liste statt Fehler. (3) `pc_folge` kann `oeffnen`, `url`, `element` (wartet bis 1,5 s auf das
  Element). (4) Gelernte Wege: `nova_core::wege` (wege.json), `weg_merken`/`wege_text`; echtzeit.js zeichnet glatte
  Aufgaben auf (`wegSchritt`: nur Namen/Tasten, nie Koordinaten/Zeichnen; Schritt-Ergebnis liefert `gedrueckt`) und
  hängt die Wege als „GELERNTE WEGE“ an die Anweisung.
- Ehrlichkeit: Anweisung „erst Werkzeug, dann reden“; `liveNurBehauptet()` hakt einmal nach, wenn das Modell eine
  PC-Handlung nur behauptet, ohne ein Werkzeug zu rufen.

## Nicht getestet
Nichts lief bisher auf echtem Windows oder gegen die echten Dienste (Twitch, open-meteo, adsb.lol, Fish Audio,
aisstream, Google) – der Bau-Rechner erreicht sie nicht. Getestet sind: die Logik (Rust-Tests), der Windows-Build
und die Oberfläche mit nachgestelltem Kern (keine Skriptfehler beim Start, lokale Befehle laufen).

## 0.66: selbstständig wie OpenClaw, Notizbuch wie Obsidian
- `tools/notizbuch.rs`: Markdown-Ordner (Einstellung `notizbuch_ordner`, sonst Dokumente\Nova-Notizbuch) als Obsidian-Tresor.
  Werkzeuge notiz_schreiben / notiz_lesen (mit Rückverweisen) / notizen_suchen / tagebuch_eintragen. `Gedächtnis/*.md`
  = Abschrift der Fakten (alle 10 Min., nur bei Änderung). `Nova/SEELE.md` geht per `context()` in jede Anfrage.
  Befehl `notizbuch_oeffnen` (obsidian://open?path=…, sonst Explorer).
- `src-tauri/herzschlag.rs`: alle `herzschlag_minuten` (Standard 30) `Nova/HERZSCHLAG.md` lesen; nur Zeilen mit „- “
  zählen; leer = keine KI-Anfrage. Läuft über `Brain::hintergrund_auftrag`, Antwort NICHTS = still, sonst Hinweis.
- `tools/skills.rs`, Lernen ohne Rückfrage (0.66.2): Ein neues Skript wird nur ohne Klick aktiv, wenn ZWEI Prüfungen
  zustimmen. Stufe 1 `harmlos()` in Rust (grob, läuft ohne PowerShell). Stufe 2 `tools/skills_pruefung.ps1`: PowerShell
  selbst zerlegt das Skript (führt es nicht aus) und lässt nur ausdrücklich erlaubte Bausteine durch; sie entscheidet.
  Jede andere Antwort als „JA“, ein Fehler oder fehlendes PowerShell = Karte mit „Freigeben“ wie immer; der Grund
  steht als Zeile „Fähigkeit <name>: …“ im Protokoll („Was macht Nova?“).
  Das Prüf-Skript wird ohne Kommentare verschickt (`pruef_skript()`): Windows erlaubt nur 32 767 Zeichen
  Befehlszeile, mit Kommentaren wären es 42 000 gewesen und PowerShell wäre nie gestartet. Ein Test wacht darüber.
  Erlaubt sind lesende Befehle (`NUR_LESEN`), Rechnen, Text- und Datumsmethoden (`METHODEN`), ein paar Helfer wie
  `[math]::Round` (`STATISCH`) und Typen wie `[int]` (`TYPEN`); `Get-CimInstance` nur mit bekannten Klassen.
  Die Prüfung läuft auch im eingeschränkten Sprachmodus (Smart App Control): Dort ist der Parser-Aufruf gesperrt,
  darum liest sie das Skript dann über `function:` ein und geht den Baum nur über Eigenschaften ab.
  Testdaten: `tools/testdaten/skills_gut.txt` und `skills_boese.txt` (365 Fälle, viele davon am 30.12.2026 mit
  PowerShell 7.7 wirklich ausgeführt: Sie haben die Testdatei gelöscht oder geleert). Die Tests mit echtem PowerShell
  laufen nur, wenn `pwsh`/`powershell.exe` im PATH ist; mit `NOVA_PRUEF_PFLICHT=1` schlagen sie sonst fehl.
  Zugesagt ist: Ein durchgelassenes Skript ändert, löscht und startet nichts. NICHT zugesagt: dass es nichts ins Netz
  trägt. Ausgeschriebene Netzwerkpfade und `-ComputerName` fallen auf; ein Pfad, den das Skript erst beim Laufen
  zusammensetzt oder als Parameter bekommt, nicht. Nie geprüft: Windows PowerShell 5.1 und echtes Windows.
  Vorher: 0.66.0 Verbotsliste, 0.66.1 Erlaubt-Liste nur in Rust (beide ließen sich umgehen, z. B. `return Remove-Item x`).
- `tools/openclaw.rs`: Werkzeug openclaw_auftrag (nur mit `openclaw_token`), POST `<openclaw_url>/v1/chat/completions`
  model "openclaw", user "nova". Adresse nur localhost oder https. In HEIKEL.
- Brillen-Brücke wieder da: `brille/` (MentraOS-App), Link `POST /brille` nur von 127.0.0.1 mit `brille.schluessel`
  im Datenordner (`Link::brille`), `brille_zugang` gibt den Schlüssel.

## 0.67.11 (PC): schneller antworten, nur Geprüftes melden, einfache Aufträge zu Ende bringen

Gemessen am 2.1.2027 mit nachgestelltem Google-Dienst und echtem Weckwort (nie mit echtem Gemini Live, nie unter
Windows): Von seinem Satzende bis zum ersten Ton vergingen bei Nova selbst 2,3 s (Satzende erkennen 1,9 s, fertigen
Ton zurückhalten 0,4 s). Jetzt rund 0,9 s, der Ton wird sofort abgespielt. Googles eigene Zeit kommt dazu.

- Satzende (`ui/echtzeit.js`, `livePruefeEnde`, alle 20 ms statt je Tonstück): Tonstücke 64 ms statt 128 ms
  (`LIVE_STUECK`). Smart Turn rechnet in einem eigenen Thread (`ui/smartturn.js`) und prüft eine Pause immer wieder,
  sobald die vorige Prüfung fertig ist; wie sicher es sein muss, hängt an der Pausenlänge (`LIVE_ENDE`). Die erste
  Prüfung beginnt nach 0,2 s Stille, auf einem langsamen PC (Prüfung über 0,18 s) erst nach 0,52 s, weil so früh
  fast nie ein klares Urteil fällt und die vergebliche Prüfung die nächste aufhält. Spätestens nach 1,3 s Stille ist
  Schluss (vorher 1,7 s). Leises im Hintergrund (unter 15 % seiner eigenen Lautstärke im Satz) hält den Satz nicht
  mehr offen. „Nur Hey Nova gesagt“ gilt nur noch direkt nach dem Weckwort mit weniger als 0,6 s Sprache danach;
  vorher warteten alle kurzen Sätze bis zu 1,7 s.
- Vorlauf: Ab seinem Sprechbeginn (bis 1,66 s) statt fester 0,38 s, damit „Hey Nova“ ganz bei Google ankommt.
- Erster Ton: `liveSofort()` gibt ihn frei, sobald feststeht, dass er Nova meint; sonst nach 0,25 s statt 0,6 s.
- Direkte Werkzeuge (`Brain::LIVE_DIREKT`, 20 Stück: Gedächtnis, Kalender, Listen, Notizbuch, Discord, Finanzen,
  Musik): Das Live-Modell ruft sie selbst auf (`live_werkzeuge`, `werkzeug_direkt`), die Wache gilt wie sonst.
  Vorher lief jeder solche Satz über `nova_auftrag` durch eine zweite KI. Lehnt Google die Einrichtung mit ihnen
  ab, verbindet Nova einmal ohne sie.
- Hände statt Abo (`Brain::ask_mit_haenden`, Feld `haende_frei`): Kommt ein Auftrag aus dem Live-Gespräch mit
  Händen und die freie KI will eine Kleinigkeit abgeben, geht er mit „HAENDE:“ sofort an das Live-Modell zurück.
  Das Abo nahm dafür den Bildschirm (`Control::begin` minimiert Novas Fenster): Nova verschwand, es dauerte, und
  oft war nichts getan. Ein Rest, den Novas Schnellweg nicht schafft, geht über `liveUebergeben` ebenfalls an die
  Hände; Getipptes und Klicks auf Karten bleiben beim Gehirn (`liveVomSchnellweg`).
- Musik ehrlich (`nova-core/medien.rs`, `src-tauri/medien.rs`): Nova liest aus der Medienanzeige von Windows
  (GlobalSystemMediaTransportControls), ersatzweise aus dem Fenstertitel von Spotify, was läuft. Gedrückt wird nur
  ein Abspielknopf, dessen Beschriftung zum Wunsch passt (`bester_knopf`), nie ein nacktes „Play“: So lief früher
  das alte oder ein fremdes Lied, und Nova sagte trotzdem „läuft“. Der Bericht beginnt mit GEPRÜFT, NICHT GESTARTET
  oder NICHT GEPRÜFT; ein neues Lied ohne eigenen Druck zählt nicht als Erfolg. Neues Werkzeug `musik_laeuft`.
- Fenster schließen (`nova-core/rueckfrage.rs`, `desktop::fenster_schliessen`): Nach WM_CLOSE sieht Nova bis 2,5 s
  nach, ob das Fenster weg ist oder eine Speichern-Rückfrage zeigt (erkannt an einem eindeutigen „Nicht speichern“,
  Knöpfe „Speichern“/„Abbrechen“ nur direkt daneben). Ohne seine Ansage fragt Nova „Speichern oder verwerfen?“ und
  drückt dann selbst; verworfen wird nie von allein. `pc_fenster` kennt dafür `speichern` (ja/nein/abbrechen).
- Protokoll („Was macht Nova?“): „Tempo:“ je Antwort (Satzende, Google, Nova), „Tempo Auftrag:“ und „Tempo Gehirn:“
  (womit die zweite KI ihre Zeit verbrachte), „Spotify …“ (gedrückter Knopf oder die gesehenen Abspielknöpfe).
- Nie geprüft: echtes Windows (Medienanzeige, UI Automation in Spotify und Paint), echtes Gemini Live, echtes
  Spotify. Geprüft: Rust-Tests, Windows-Übersetzung, nachgestellte Oberfläche (Playwright).

## 0.67.12 (PC): nur auf „Hey Nova“, Zweitbildschirm sehen, keine allgemeinen Fragen, Hinweise zum Thema

Sein Wunsch (2.1.2027): Nova redet rein, obwohl er nicht „Hey Nova“ gesagt hat; Nova sieht nur den Hauptbildschirm,
nicht den Zweitbildschirm (Hochformat, ganz links); keine Fragen wie „Was steht heute noch an?“; stattdessen Hinweise
zum Thema (z. B. bei Finanzen: fehlt etwas, sieht etwas komisch aus).

- Zuhören (`ui/echtzeit.js`, `liveDarf`): Nach gemeinsamer Arbeit am PC galt 45 s lang jeder Satz auch ohne „Nova“
  (`zusammen`) – weg. Antwort auf Novas eigene Frage nur noch kurz (bis 8 Wörter) und in den ersten 10 s (vorher 20 s,
  beliebig lang). Das Ohr bleibt nach einer Antwort nur offen, wenn Nova etwas gefragt hat (nicht mehr nach PC-Arbeit).
  „Du bist nicht gemeint“ / „ich rede nicht mit dir“ → still, auch mit Namen (`liveNichtGemeint`,
  `angesprochen::nicht_gemeint`).
- Bildschirme: Die Bildschirme zählen von links. Bei ihm ist der Zweitbildschirm (Hochformat) Nummer 1 und der
  Hauptbildschirm Nummer 2 – die Anweisung sagte dem Live-Modell aber „bildschirm=2 für den zweiten Monitor“, also sah
  es immer den Hauptbildschirm. Jetzt nimmt `pc_schauen` auch Wörter (`zweit`, `haupt`, `hochformat` …,
  `hand::bildschirm_wunsch`), ein Bildschirm im Hochformat gilt als Zweitbildschirm. Und: Nach `pc_schauen` auf dem
  Zweitbildschirm sprang der nächste Klick zum Bildschirm mit dem vorderen Fenster zurück (Klick landete auf dem
  falschen Bildschirm) – eine ausdrückliche Wahl gilt jetzt 90 s ab dem letzten Schritt dort (`bildschirm_gewaehlt`).
  `bildschirm_ansehen` (Gehirn) nimmt ohne Angabe ALLE Bildschirme (je mit Beschriftung), sonst Wort oder Nummer.
- Fragen: PERSONA, PROACTIVE, GREETING und Live-Anweisung verbieten allgemeine Fragen; stattdessen konkrete Hinweise
  zum laufenden Thema oder nichts.
- Finanzen: `tools::finanzen::auffaelligkeiten` prüft seine echten Buchungen (doppelt eingetragen, was die letzten zwei
  Monate kam und jetzt fehlt, ungewöhnlich hoch gegenüber den Vormonaten, Datum in der Zukunft, größere Beträge unter
  „Sonstiges“, Lohn fehlt). Steht unter „Auffällig“ in `finanzen`/`finanz_buchungen`; beim Öffnen des Cockpits sagt
  Nova den wichtigsten Punkt (`finanz_hinweise`).

## 0.67.14 (PC): Spiele ohne Knöpfe (Minecraft)

Sein Beispiel (2.1.2027): Minecraft-Serverliste, „BLOCKIFY“ steht ganz oben, Nova sagt „ich find Blockify dort
nicht“. Spiele melden über Windows keine Knöpfe; `pc_element`/`pc_folge` fanden den Namen nicht, und das Modell gab
auf, statt ins Bild zu schauen. Jetzt sagt das Ergebnis ausdrücklich, dass es trotzdem im Bild sein kann und mit
`pc_klick`/`pc_doppelklick` angeklickt werden soll (`BILD_STATT_LISTE`), und die Live-Anweisung sagt: In Spielen nur
mit dem Bild arbeiten, nie „nicht gefunden“ sagen, solange es im Bild steht. Enthält 0.67.13 (Glas-Look, db4ego).
