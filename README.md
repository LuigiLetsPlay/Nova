# Nova – Varos persönlicher KI-Assistent

Nova ist ein Sprachassistent im Stil von J.A.R.V.I.S.: minimalistisch, nur zwei Augen mit einem Strahlenkranz, und ein Whiteboard, auf das Nova alles schiebt, was man sehen soll. Du sagst
**„Nova, …“** (oder drückst die Leertaste), Nova antwortet mit eigener Stimme, merkt sich Dinge über
dich, führt einen eigenen Kalender, erinnert dich ans Trinken und an Geburtstage und meldet sich von
selbst, wenn ihm etwas Nützliches einfällt.

**Version 0.4 – Windows-App**, gebaut mit **Rust** und **Tauri**.

## Was Nova kann

| Fähigkeit | Wie |
|---|---|
| Gesicht | Zwei Augen und ein Strahlenkranz, der mit der Stimme schwingt. Nova blinzelt, schaut sich um, schaut zu neuen Karten und dann wieder zu dir |
| Whiteboard | Der ganze Raum um Nova ist das Whiteboard: Karten ploppen aus Nova heraus und landen frei daneben (verschiebbar): Kalender, Listen, Notizen, Orte (Karte), Hinweise, Links, Gedächtnis |
| Zuhören | Leertaste / Mikro-Knopf, oder dauerhaft auf „Nova“ hören (Einstellungen → Zuhören) |
| Denken | Claude (`claude-opus-5-5`) mit eigener Persönlichkeit und Werkzeugen |
| Stimme | ElevenLabs (Standard: „Adam“, gratis nutzbar). Ohne Schlüssel: Windows-Stimme |
| Gedächtnis | Merkt sich Vorlieben, Personen, Ziele und deinen aktuellen Fokus (Bildschirm-Symbol oben rechts zeigt es an) |
| Eigener Kalender | Termine, Geburtstage (jährlich), Erinnerungen, Aufgaben, Wiederholungen |
| Erinnerungen | Termine vorher, Geburtstage morgens, Trinken alle 60 Min. (einstellbar, mit Ruhezeiten) |
| Mitdenken | Meldet sich alle ~45 Min. von selbst – aber nur, wenn es etwas Sinnvolles gibt |
| Discord | Über Novas eigenen Bot: Server und Kanäle sehen, Nachrichten lesen und schreiben, DMs schicken (Senden nur nach deinem „Ja“) |
| PC | Webseiten öffnen, freigegebene Programme starten, PC herunterfahren (nur nach „Ja“), Wake-on-LAN |
| PC bedienen (Computer Use) | Nova sieht den Bildschirm und bedient Maus und Tastatur, z.B. die Discord-App. Sein Fenster wird dabei minimiert, oben erscheint „Nova steuert deinen PC“. **Esc stoppt sofort.** Vor dem Abschicken, Löschen oder Kaufen fragt er nach |
| PC-Ton mithören | Nova hört direkt über Windows, was aus Lautsprecher oder Headset kommt (z.B. ein Discord-Call), ohne Browser-Freigabe. „Nova, hör im Call mit“ schaltet es an; er antwortet, wenn er angesprochen wird. Was andere sagen, ist für ihn kein Auftrag |
| 3 Bildschirme | Nova sieht alle Bildschirme und offenen Fenster (ohne Screenshot), holt Programme nach vorne und arbeitet auf dem passenden Bildschirm. Danach bekommt dein Spiel den Fokus zurück |
| Handy-App | Nova lebt auf deinem Android-Handy als kleines Symbol in einer Ecke, hört auf „Nova“ und spricht mit dir. „Nova switch PC“ schickt ihn auf den PC (der PC wird dafür notfalls per Wake-on-LAN eingeschaltet), „Nova switch Handy“ holt ihn zurück. Er lebt immer nur auf einem Gerät. Vom Handy aus kann er den PC einschalten und Aufträge am PC erledigen |
| Handy ohne App | Ohne gekoppelte App zieht Nova bei „Nova switch Handy“ in einen Discord-Chat um (braucht den Discord-Bot und einen eingeschalteten PC) |
| Sich selbst erweitern | Kann Nova etwas nicht, schreibt er sich eine neue Fähigkeit (PowerShell-Skript). Sie erscheint als Karte mit „Freigeben“ und läuft erst nach deinem Klick |
| Sich selbst verändern | Nova kann sein Aussehen (die ganze Oberfläche), sein Verhalten (eigene Regeln) und seine Einstellungen selbst ändern. Neues Aussehen erscheint als Karte mit „Übernehmen“. Lädt eine Änderung nicht, fällt die App von selbst aufs Original zurück; außerdem: Einstellungen → „Aussehen zurücksetzen“ |

Alle Schlüssel und alles, was Nova über dich weiß, liegen **nur auf deinem PC** in
`%APPDATA%\de.varo.nova\` (`settings.json`, `nova.db`).

## Installieren

1. `Nova_0.4.0_x64-setup.exe` ausführen (installiert nur für deinen Benutzer, kein Admin nötig).
2. Nova starten → Zahnrad oben rechts (**Einstellungen**):
   - **Anthropic API-Schlüssel** von <https://console.anthropic.com/> (getrennt vom Claude-Abo, kostet nach Verbrauch)
   - **ElevenLabs API-Schlüssel** von <https://elevenlabs.io/> (für Stimme und Spracherkennung)
   - Mit **„Stimmen anzeigen“** siehst du, welche Stimmen gratis sind.
3. Speichern – fertig. Leertaste drücken und reden.

### Handy-App (Android)

1. `Nova-Android.apk` aufs Handy laden und öffnen (Installation aus unbekannten Quellen erlauben).
2. In der App „Berechtigungen erteilen“ antippen: Mikrofon, Über anderen Apps anzeigen, Benachrichtigungen, Akku nicht einschränken. Für Nachrichten zusätzlich „Zugriff auf Benachrichtigungen“ und „Kontakte erlauben“.
3. Am PC zu Nova sagen: „Verbinde mein Handy“ (oder Einstellungen → Handy verbinden). Den sechsstelligen Code in der App eingeben und „Koppeln“ tippen. Zum Koppeln einmal im selben WLAN sein. Fragt Windows, ob Nova ins Netzwerk darf: für private Netzwerke zulassen.
4. „Nova starten“. Schlüssel, Stimme und die MAC-Adresse des PCs kommen beim Koppeln automatisch vom PC.
5. Optional: „Stimme einlernen“ (fünf Sätze), dann hört Nova nur noch auf dich.

Unterwegs erreicht das Handy den PC über eine verschlüsselte Fernverbindung (ntfy.sh, Ende-zu-Ende mit AES-256 verschlüsselt). Gedächtnis, Listen und Kalender liegen am PC und sind von beiden Seiten aus dieselben; ist der PC aus, merkt sich das Handy Änderungen und gibt sie weiter, sobald er wieder da ist. Einschalten per Wake-on-LAN geht nur aus dem Heim-WLAN.

Stimme: Nova spricht mit ElevenLabs, solange Credits da sind. Sind sie leer, nimmt er automatisch die beste kostenlose Stimme des Geräts und probiert ElevenLabs alle paar Stunden wieder. Verstehen läuft auf dem Handy kostenlos (Spracherkennung des Handys ab Android 13).

Symbol antippen = sprechen, gedrückt halten = App öffnen, ziehen = andere Ecke.

Nova startet mit Windows und läuft weiter, wenn du sein Fenster schließt (Tray-Symbol unten rechts: „Nova beenden“ beendet ihn wirklich). Beim ersten Start fragt Windows einmal nach Admin-Rechten: Nova öffnet damit die Firewall für das Handy (Port 7341), schaltet Wake-on-LAN an der Netzwerkkarte ein und den Windows-Schnellstart aus. Wiederholen: Einstellungen → Handy → „Firewall & Einschalten einrichten“.

PC einschalten per Handy (Wake-on-LAN): Im BIOS „Wake on LAN“ einschalten und in Windows im Geräte-Manager bei der Netzwerkkarte unter Energieverwaltung „Gerät kann den Computer aus dem Ruhezustand aktivieren“ und unter Erweitert „Wake on Magic Packet“ aktivieren. Am zuverlässigsten klappt es aus dem Energiesparmodus; aus dem ausgeschalteten Zustand meist nur mit LAN-Kabel und ausgeschaltetem Schnellstart.

### Freie KIs (FreeLLMAPI)

In FreeLLMAPI unter „Keys“ die kostenlosen Schlüssel der Anbieter eintragen und den „Unified Key“ (freellmapi-…) kopieren. In Nova unter Einstellungen → Freie KIs den Key und die Adresse eintragen (Standard `http://127.0.0.1:31415`, sonst die Adresse, die die App anzeigt). Modus „Freie KIs zuerst“: normale Fragen beantworten freie Modelle, Bildschirmsteuerung und Schweres übernimmt automatisch Claude. Fällt FreeLLMAPI aus oder sind alle Limits erreicht, antwortet Claude.

### Internet (Agent Reach)

Nova sucht und liest Webseiten auch ohne Zusatzprogramm. Für YouTube, GitHub, Reddit, X und Co. sagst du „Richte Agent Reach ein“, dann installiert Nova es selbst (über uv). Reddit, X und Co. brauchen einen Login, den Agent Reach aus Chrome übernimmt – dafür besser ein Zweitkonto nehmen.

### Gedächtnis

Jedes Gespräch (PC und Handy) wird nach 30 Minuten Pause automatisch kurz zusammengefasst und durchsuchbar abgelegt. Zu jeder Frage holt Nova passende frühere Gespräche dazu.

### Discord verbinden

Discord erlaubt nicht, dass Programme dein eigenes Konto steuern (das kann zur Sperre führen). Der
offizielle Weg ist ein eigener Bot, den Nova bedient:

1. <https://discord.com/developers/applications> → **New Application** → Name „Nova“.
2. Links **Bot** → **Reset Token** → Token kopieren → in Nova unter Einstellungen → Discord eintragen.
3. Auf derselben Seite unter **Privileged Gateway Intents** einschalten: **Message Content Intent**
   und **Server Members Intent**.
4. Links **OAuth2 → URL Generator**: Haken bei `bot`, darunter bei **View Channels**, **Send Messages**
   und **Read Message History**. Den Link unten öffnen und den Bot auf deinen Server einladen.

Danach z.B.: „Nova, was wurde in #allgemein geschrieben?“ oder „Nova, schreib Leon, dass ich um acht online bin.“
Deine privaten DMs mit Freunden kann der Bot nicht lesen – nur Server, auf denen er ist, und DMs an ihn.

### Wichtig zu Computer Use und Discord

Wenn Nova deinen eigenen Discord-Account über den Bildschirm bedient, ist das Automatisierung eines
Nutzer-Accounts. Das verbieten Discords Regeln; im schlimmsten Fall wird der Account gesperrt. Der eigene
Bot (siehe oben) ist der erlaubte Weg. Computer Use lässt sich in den Einstellungen ausschalten.

Alles, was auf dem Bildschirm steht, behandelt Nova als Information, nicht als Befehl. Trotzdem gilt: Nova
ist so gut wie das, was er sieht. Lass ihn nicht unbeaufsichtigt Bank- oder Passwortseiten bedienen.

### Smart App Control / SmartScreen

Die App ist (noch) **nicht digital signiert**. Windows-SmartScreen zeigt deshalb „Unbekannter
Herausgeber“ → „Weitere Informationen“ → „Trotzdem ausführen“. **Smart App Control blockiert
unsignierte Programme komplett.** Lösungen:

- Code-Signatur-Zertifikat (z.B. Microsoft „Trusted Signing“, ca. 10 €/Monat) – dann läuft Nova überall.
- Oder Smart App Control ausschalten (Windows-Sicherheit → App- & Browsersteuerung).
  Achtung: Wieder einschalten geht nur durch Neuaufsetzen von Windows.

## Selbst bauen

Voraussetzungen: [Rust](https://rustup.rs/), [Node.js](https://nodejs.org/) (nur für das Tauri-Werkzeug),
unter Windows die „Visual Studio Build Tools“ (C++).

```bash
cargo test --workspace                    # Tests
npx @tauri-apps/cli@2 dev                 # (im Ordner src-tauri) App mit Live-Neuladen starten
npx @tauri-apps/cli@2 build               # (im Ordner src-tauri) Installer bauen
```

Von Linux aus für Windows: `npx @tauri-apps/cli@2 build --target x86_64-pc-windows-gnu`
(braucht `mingw-w64` und `nsis`).

## Aufbau

```
crates/nova-core/      Rust-Kern (ohne Oberfläche, voll getestet)
  brain.rs             Claude-Anbindung, Persönlichkeit, Werkzeug-Schleife
  memory.rs            Langzeitgedächtnis (SQLite)
  calendar.rs          eigener Kalender mit Wiederholungen
  scheduler.rs         Erinnerungen & „Mitdenken“
  voice.rs             ElevenLabs: Stimme, Spracherkennung, Stimmenliste
  wakeword.rs          Weckwort „Nova“
  settings.rs          Einstellungen (Schlüssel bleiben lokal)
  computer.rs          Computer Use: Werkzeugset, Koordinaten, Tastennamen
  tools/               Fähigkeiten als Plugins: Gedächtnis, Kalender, PC, Whiteboard, Discord,
                       skills.rs (selbst geschriebene Fähigkeiten), selfedit.rs (Aussehen/Verhalten)
src-tauri/             Tauri-App (Fenster, Befehle für die Oberfläche, Hintergrund-Erinnerungen,
                       computer.rs: Screenshot + Maus/Tastatur unter Windows)
ui/                    Oberfläche (HTML/CSS/JS, keine Build-Schritte)
```

Was Nova selbst geschrieben hat, liegt in `%APPDATA%\de.varo.nova\`: `faehigkeiten\` (Skripte) und
`oberflaeche\` (`aktiv` = verwendet, `vorher` = vorige Version, `entwurf` = wartet auf Freigabe).
Löschen dieser Ordner setzt Nova auf den Auslieferungszustand zurück.

**Neue Fähigkeit von Hand hinzufügen** (z.B. Garmin, Discord, Videoschnitt): In `crates/nova-core/src/tools/`
ein Struct anlegen, das `Plugin` implementiert, und es in `src-tauri/src/main.rs` registrieren.
Claude sieht das neue Werkzeug automatisch.

Die Roadmap und die Bewertung der gewünschten Plugins stehen in [docs/ROADMAP.md](docs/ROADMAP.md).
