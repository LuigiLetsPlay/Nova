// Nova auf der Brille (MentraOS). Läuft auf varos PC neben Nova:
// Brille → Mentra-Cloud (Spracherkennung) → diese App → Nova am PC (127.0.0.1:7341/brille) → Antwort ins Display.
// Sicherheit: nur Mentra-Konten aus ERLAUBTE_NUTZER; Nova antwortet nur auf Anfragen vom eigenen PC mit Brillen-Schlüssel.
import { AppServer, AppSession } from "@mentra/sdk";

const muss = (n: string): string => {
  const v = (process.env[n] ?? "").trim();
  if (!v) { console.error(`Fehlt in .env: ${n}`); process.exit(1); }
  return v;
};
const PACKAGE_NAME = muss("PACKAGE_NAME");
const API_KEY = muss("MENTRAOS_API_KEY");
const SCHLUESSEL = muss("NOVA_SCHLUESSEL");
const ERLAUBT = muss("ERLAUBTE_NUTZER").split(",").map((s) => s.trim().toLowerCase()).filter(Boolean);
const NOVA = "http://127.0.0.1:7341/brille"; // fest: Nova nimmt Brillen-Anfragen nur vom eigenen PC an
const VORLESEN = (process.env.VORLESEN ?? "1") === "1";
const IMMER = process.env.IMMER_ZUHOEREN === "1";
const PORT = Number(process.env.PORT || 3000);

const WECK = /\bnova\b[\s,.!?:-]*/i;
const NACHFRAGE_MS = 8000; // so lange nach einer Antwort geht der nächste Satz ohne „Nova“
const SEITE = 180; // Zeichen pro Display-Seite

async function frageNova(text: string): Promise<string> {
  const r = await fetch(NOVA, {
    method: "POST",
    headers: { Authorization: `Bearer ${SCHLUESSEL}`, "Content-Type": "application/json" },
    body: JSON.stringify({ text }),
    signal: AbortSignal.timeout(90_000),
  });
  const j = (await r.json().catch(() => ({}))) as { antwort?: string; fehler?: string };
  if (!r.ok) throw new Error(j.fehler || `Nova antwortet mit ${r.status}`);
  return (j.antwort || "").trim() || "…";
}

/** Fürs kleine Display: Markdown weg, in Seiten teilen (an Satz-/Wortgrenzen) */
function seiten(text: string): string[] {
  const t = text.replace(/[*_#`>]+/g, "").replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/\s+/g, " ").trim();
  const out: string[] = [];
  let rest = t;
  while (rest.length > SEITE) {
    let cut = Math.max(rest.lastIndexOf(". ", SEITE), rest.lastIndexOf("? ", SEITE), rest.lastIndexOf("! ", SEITE));
    if (cut < SEITE * 0.5) cut = rest.lastIndexOf(" ", SEITE);
    if (cut <= 0) cut = SEITE;
    out.push(rest.slice(0, cut + 1).trim());
    rest = rest.slice(cut + 1).trim();
  }
  if (rest) out.push(rest);
  return out.slice(0, 8);
}

class NovaBrille extends AppServer {
  protected async onSession(session: AppSession, _sessionId: string, userId: string): Promise<void> {
    if (!ERLAUBT.includes(String(userId).toLowerCase())) {
      console.warn(`Fremdes Mentra-Konto abgewiesen: ${userId}`);
      session.layouts.showTextWall("Nova: kein Zugang");
      return;
    }
    session.layouts.showTextWall("Nova ist da – sag „Nova, …“");
    let offenBis = 0;
    let laeuft = false;
    let seitenTimer: ReturnType<typeof setTimeout> | null = null;

    const zeigen = (text: string) => {
      if (seitenTimer) clearTimeout(seitenTimer);
      const s = seiten(text);
      let i = 0;
      const weiter = () => {
        session.layouts.showTextWall(s.length > 1 ? `${s[i]}  (${i + 1}/${s.length})` : s[i]);
        i++;
        if (i < s.length) seitenTimer = setTimeout(weiter, 6000);
      };
      weiter();
    };

    session.events.onTranscriptionForLanguage("de-DE", async (d) => {
      if (!d.isFinal || laeuft) return;
      const roh = (d.text || "").trim();
      if (!roh) return;
      const m = WECK.exec(roh);
      if (!m && !IMMER && Date.now() > offenBis) return;
      const text = m ? roh.slice(m.index + m[0].length).trim() : roh;
      if (!text) { session.layouts.showTextWall("Ja?"); offenBis = Date.now() + NACHFRAGE_MS; return; }
      laeuft = true;
      session.layouts.showTextWall("…");
      try {
        const antwort = await frageNova(text);
        zeigen(antwort);
        if (VORLESEN) await session.audio.speak(antwort).catch(() => {});
        offenBis = Date.now() + NACHFRAGE_MS;
      } catch (e) {
        session.layouts.showTextWall("Nova am PC nicht erreichbar");
        console.warn("Nova:", e);
      } finally {
        laeuft = false;
      }
    });
  }
}

const app = new NovaBrille({ packageName: PACKAGE_NAME, apiKey: API_KEY, port: PORT });
app.start().then(() => console.log(`Nova-Brille läuft auf Port ${PORT}`)).catch((e) => { console.error(e); process.exit(1); });
