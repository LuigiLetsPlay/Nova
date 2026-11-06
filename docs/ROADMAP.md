# Nova – Roadmap

## Ausbaustufen

1. **Windows-App (jetzt, v0.5):** Augen + Whiteboard, Sprache, Gedächtnis, Kalender, Erinnerungen, PC-Steuerung,
   Computer Use (Bildschirm + Maus/Tastatur), Selbsterweiterung (eigene Skripte) und Selbstveränderung
   (Aussehen, Verhalten, Einstellungen). Grenze: Novas Rust-Kern selbst kann er nicht neu kompilieren
   (dafür bräuchte es Rust auf dem PC, und Smart App Control würde die selbst gebaute exe blockieren).
2. **Server (24/7):** Der Rust-Kern (`nova-core`) läuft zusätzlich auf einem kleinen Server oder neben
   einem Agent-System wie Hermes, damit Erinnerungen und Aufgaben weiterlaufen, wenn der PC aus ist.
   Der PC wird dann per Wake-on-LAN geweckt.
3. **Handy (v0.8, Android):** Eigene Kotlin-App in `android/`. Nova lebt dort als schwebendes Symbol, hört
   zu, spricht (Claude direkt vom Handy, kostenlose Geräte-Stimme) und zieht per „Nova switch PC/Handy“
   zwischen den Geräten um. Verbindung im Heimnetz (Port 7341) und unterwegs über eine verschlüsselte
   ntfy-Fernverbindung. Gedächtnis, Listen und Kalender sind die des PCs (offline gepuffert).
   Schnellantworten auf Nachrichten über Benachrichtigungen, Stimmschloss per Stimmprofil.
4. **Ray-Ban Meta Display:** Das Handy wird zur Brücke zur Brille. Was Meta fremden Apps erlaubt
   (Display, Dauer-Kamera), muss beim Bau geprüft werden.

## Integrationen

| Wunsch | Weg | Stufe | Einschätzung |
|---|---|---|---|
| ElevenLabs-Stimme + Spracherkennung | REST-API | ✅ | |
| Eigener Kalender, Trinken, Geburtstage | nova-core | ✅ | |
| PC an/aus | Herunterfahren ✅, Einschalten per Wake-on-LAN vom Handy ✅ | ✅ | nur im Heimnetz |
| Websuche | Claudes eingebautes Websuche-Werkzeug | nächster Schritt | |
| Discord | eigener Bot | ✅ | Server-Kanäle und DMs über den Bot; das eigene Konto zu steuern verbietet Discord |
| Twitch | offizielle API | 2 | gut machbar |
| Garmin (Puls, Schritte) | Garmin Health API / Export übers Handy | 2–3 | offizielle API nur auf Antrag |
| Videos schneiden | Video-Studio am PC (FFmpeg, yt-dlp, Whisper/ElevenLabs-Untertitel, Remotion, HyperFrames, Skills) | 2 | ✅ 0.10 |
| Anrufe | Telefonie-Dienst (z.B. Twilio) | 3 | über die eigene Handynummer nur eingeschränkt |
| WhatsApp / Instagram / TikTok | – | später | offizielle Schnittstellen für Privatkonten stark beschränkt |

## Gewünschte Plugins (noch nicht eingebaut)

Viele davon (Ponytail, Headroom, Claude Mem, Setup, Task Observer) sind Erweiterungen für **Claude
Code**, also fürs Programmieren – sie laufen nicht *in* Nova. Fremder Code bekommt erst Zugriff auf
Gedächtnis, Kalender und PC, wenn er geprüft ist.

| Plugin | Einschätzung |
|---|---|
| Ponytail, Headroom | Token sparen – Nova nutzt dafür bereits Prompt-Caching und „Tempo: schnell“ |
| Claude Mem | Nova hat ein eigenes Gedächtnis |
| Awesome Free LLM APIs | Vorsicht: private Daten würden über fremde Anbieter laufen |
| Strix | Pentest-Werkzeug – kann Nova später testen, schützt aber nicht von selbst |
| Agent Reach | Alternative: Claudes eingebaute Websuche |
| Open Montage, Remotion | Kandidaten für Videoschnitt auf dem Server |
| Hermes | Kandidat für die Server-Stufe |
