# Nova auf der Brille (MentraOS)

So läuft es: Brille → Mentra-Handy-App → Mentra-Cloud (Spracherkennung) → **diese kleine App auf deinem PC** → Nova → Antwort im Brillen-Display (und vorgelesen).

Nova selbst bleibt zu: Brillen-Fragen nimmt Nova nur vom eigenen PC an, mit deinem Brillen-Schlüssel. Ins Internet geht nur diese Brillen-App, und die lässt nur dein Mentra-Konto durch.

## Was du brauchst
- Smart Glasses mit MentraOS (z. B. Even Realities G1 oder Mentra Live) und die MentraOS-App auf dem Handy
- Bun (bun.sh) auf dem PC
- ngrok mit kostenloser fester Adresse (Static Domain), damit die Mentra-Cloud die App erreicht. Kostet nichts.

## Einrichten (einmal)
1. **console.mentra.glass** → mit deinem Mentra-Konto anmelden → *Create App*
   - Package Name: `com.varo.nova`
   - Public URL: deine ngrok-Adresse (z. B. `https://dein-name.ngrok-free.app`)
   - Berechtigung **Microphone** hinzufügen
   - Den **API Key** kopieren
2. In diesem Ordner `.env.example` nach `.env` kopieren und ausfüllen:
   - `MENTRAOS_API_KEY` = der Key aus Schritt 1
   - `NOVA_SCHLUESSEL=…` → in Nova: Einstellungen → Brille → **Brillen-Schlüssel kopieren**, dann die ganze Zeile einfügen
   - `ERLAUBTE_NUTZER` = die E-Mail deines Mentra-Kontos
3. Einmal im Ordner: `bun install` (lädt das offizielle Mentra-SDK)

## Starten
- Fenster 1: `bun run start`
- Fenster 2: `ngrok http --url=dein-name.ngrok-free.app 3000`
- In der MentraOS-App auf dem Handy die App „Nova“ starten

## Benutzen
- „**Nova**, wie wird das Wetter morgen?“ → Antwort erscheint im Display (lange Antworten in Seiten) und wird vorgelesen.
- Bis 8 Sekunden nach einer Antwort geht der nächste Satz auch ohne „Nova“.
- Nur „Nova“ allein → im Display steht „Ja?“
- Nova am PC muss laufen.
