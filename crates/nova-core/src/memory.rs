//! Langzeitgedächtnis: Fakten über Varo, Profil (z.B. aktueller Fokus) und Gesprächsverlauf.

use crate::db::{now_iso, Db};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Fact {
    pub id: i64,
    pub category: String,
    pub content: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogLine {
    pub role: String,
    pub text: String,
    pub ts: String,
}

/// Zusammenfassung eines vergangenen Gesprächs (wie bei Claude-Mem: komprimiert, durchsuchbar).
#[derive(Debug, Clone, Serialize)]
pub struct Episode {
    pub id: i64,
    pub ts: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogHit {
    pub id: i64,
    pub role: String,
    pub text: String,
    pub ts: String,
}

/// Suchbegriff -> FTS5-Abfrage: wichtige Wörter, ODER-verknüpft, Präfixsuche.
pub fn fts_query(text: &str) -> Option<String> {
    const STOP: [&str; 40] = [
        "aber", "alle", "also", "auch", "bitte", "dann", "dass", "denn", "dich", "dein", "deine", "doch", "eine",
        "einen", "einer", "habe", "hast", "hat", "ich", "ihr", "kann", "kannst", "mal", "mein", "meine", "mich",
        "mir", "noch", "nova", "oder", "schon", "sein", "sich", "sind", "und", "was", "wenn", "wie", "wir", "nicht",
    ];
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_lowercase())
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(&w.as_str()))
        .take(12)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    if words.is_empty() { None } else { Some(words.join(" OR ")) }
}

#[derive(Clone)]
pub struct Memory {
    db: Db,
}

impl Memory {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    #[cfg(test)]
    pub(crate) fn db(&self) -> &Db {
        &self.db
    }

    pub fn remember(&self, content: &str, category: &str) -> anyhow::Result<i64> {
        let content = content.trim();
        anyhow::ensure!(!content.is_empty(), "Leerer Fakt");
        let category = match category.trim().to_lowercase() {
            c if c.is_empty() => "allgemein".to_string(),
            c => c,
        };
        let conn = self.db.conn();
        let existing: Option<i64> = conn
            .query_row(
                "SELECT id FROM facts WHERE lower(content) = lower(?1)",
                [content],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        conn.execute(
            "INSERT INTO facts (category, content, created_at) VALUES (?1, ?2, ?3)",
            params![category, content, now_iso()],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn forget(&self, id: i64) -> anyhow::Result<bool> {
        Ok(self
            .db
            .conn()
            .execute("DELETE FROM facts WHERE id = ?1", [id])?
            > 0)
    }

    pub fn facts(&self) -> anyhow::Result<Vec<Fact>> {
        self.query_facts(
            "SELECT id, category, content, created_at FROM facts ORDER BY category, id",
            "",
        )
    }

    pub fn search(&self, text: &str) -> anyhow::Result<Vec<Fact>> {
        self.query_facts(
            "SELECT id, category, content, created_at FROM facts WHERE content LIKE ?1 ORDER BY id",
            &format!("%{text}%"),
        )
    }

    fn query_facts(&self, sql: &str, arg: &str) -> anyhow::Result<Vec<Fact>> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(sql)?;
        let map = |r: &rusqlite::Row| {
            Ok(Fact {
                id: r.get(0)?,
                category: r.get(1)?,
                content: r.get(2)?,
                created_at: r.get(3)?,
            })
        };
        let rows = if sql.contains("?1") {
            stmt.query_map([arg], map)?.collect::<Result<Vec<_>, _>>()?
        } else {
            stmt.query_map([], map)?.collect::<Result<Vec<_>, _>>()?
        };
        Ok(rows)
    }

    pub fn set_profile(&self, key: &str, value: &str) -> anyhow::Result<()> {
        self.db.conn().execute(
            "INSERT INTO profile (key, value, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now_iso()],
        )?;
        Ok(())
    }

    pub fn get_profile(&self, key: &str) -> Option<String> {
        self.db
            .conn()
            .query_row("SELECT value FROM profile WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .ok()
            .flatten()
    }

    /// Profil ohne interne Schlüssel (die mit `_` beginnen).
    pub fn profile(&self) -> anyhow::Result<BTreeMap<String, String>> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare("SELECT key, value FROM profile")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (k, v) = row?;
            if !k.starts_with('_') {
                out.insert(k, v);
            }
        }
        Ok(out)
    }

    pub fn log(&self, role: &str, text: &str) -> anyhow::Result<()> {
        let conn = self.db.conn();
        conn.execute(
            "INSERT INTO conversation_log (role, text, ts) VALUES (?1, ?2, ?3)",
            params![role, text, now_iso()],
        )?;
        let id = conn.last_insert_rowid();
        conn.execute("INSERT INTO log_fts(rowid, text) VALUES (?1, ?2)", params![id, text])?;
        Ok(())
    }

    /// Gesprächszeilen nach `after_id`, die noch in keiner Zusammenfassung stecken (höchstens `limit`).
    pub fn log_since(&self, after_id: i64, limit: usize) -> anyhow::Result<Vec<LogHit>> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(
            "SELECT id, role, text, ts FROM conversation_log WHERE id > ?1 ORDER BY id LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![after_id, limit as i64], |r| {
                Ok(LogHit { id: r.get(0)?, role: r.get(1)?, text: r.get(2)?, ts: r.get(3)? })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn max_log_id(&self) -> i64 {
        self.db
            .conn()
            .query_row("SELECT IFNULL(MAX(id), 0) FROM conversation_log", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /// Wie viel Nova weiß: (gemerkte Fakten, Gesprächs-Zusammenfassungen, Sätze im Verlauf).
    pub fn counts(&self) -> (i64, i64, i64) {
        let conn = self.db.conn();
        let n = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
        (
            n("SELECT COUNT(*) FROM facts"),
            n("SELECT COUNT(*) FROM episodes"),
            n("SELECT COUNT(*) FROM conversation_log"),
        )
    }

    /// Bis zu welcher Gesprächszeile schon zusammengefasst wurde.
    pub fn episodes_upto(&self) -> i64 {
        self.db
            .conn()
            .query_row("SELECT IFNULL(MAX(upto_log_id), 0) FROM episodes", [], |r| r.get(0))
            .unwrap_or(0)
    }

    pub fn add_episode(&self, summary: &str, upto_log_id: i64, ts: &str) -> anyhow::Result<i64> {
        let conn = self.db.conn();
        conn.execute(
            "INSERT INTO episodes (ts, summary, upto_log_id) VALUES (?1, ?2, ?3)",
            params![ts, summary.trim(), upto_log_id],
        )?;
        let id = conn.last_insert_rowid();
        conn.execute("INSERT INTO episodes_fts(rowid, summary) VALUES (?1, ?2)", params![id, summary.trim()])?;
        Ok(id)
    }

    pub fn recent_episodes(&self, limit: usize) -> Vec<Episode> {
        let conn = self.db.conn();
        let Ok(mut stmt) = conn.prepare("SELECT id, ts, summary FROM episodes ORDER BY id DESC LIMIT ?1") else {
            return vec![];
        };
        let mut rows: Vec<Episode> = stmt
            .query_map([limit as i64], |r| Ok(Episode { id: r.get(0)?, ts: r.get(1)?, summary: r.get(2)? }))
            .map(|it| it.filter_map(Result::ok).collect())
            .unwrap_or_default();
        rows.reverse();
        rows
    }

    /// Passende frühere Gespräche (Zusammenfassungen), beste zuerst.
    pub fn search_episodes(&self, text: &str, limit: usize) -> Vec<Episode> {
        let Some(q) = fts_query(text) else { return vec![] };
        let conn = self.db.conn();
        let Ok(mut stmt) = conn.prepare(
            "SELECT e.id, e.ts, e.summary FROM episodes_fts f JOIN episodes e ON e.id = f.rowid \
             WHERE episodes_fts MATCH ?1 ORDER BY bm25(episodes_fts) LIMIT ?2",
        ) else {
            return vec![];
        };
        stmt.query_map(params![q, limit as i64], |r| Ok(Episode { id: r.get(0)?, ts: r.get(1)?, summary: r.get(2)? }))
            .map(|it| it.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Passende einzelne Gesprächszeilen (ohne die neuesten `skip_recent`), beste zuerst.
    pub fn search_log(&self, text: &str, limit: usize, skip_recent: i64) -> Vec<LogHit> {
        let Some(q) = fts_query(text) else { return vec![] };
        let conn = self.db.conn();
        let max: i64 = conn
            .query_row("SELECT IFNULL(MAX(id), 0) FROM conversation_log", [], |r| r.get(0))
            .unwrap_or(0);
        let Ok(mut stmt) = conn.prepare(
            "SELECT c.id, c.role, c.text, c.ts FROM log_fts f JOIN conversation_log c ON c.id = f.rowid \
             WHERE log_fts MATCH ?1 AND c.id <= ?2 ORDER BY bm25(log_fts) LIMIT ?3",
        ) else {
            return vec![];
        };
        stmt.query_map(params![q, max - skip_recent, limit as i64], |r| {
            Ok(LogHit { id: r.get(0)?, role: r.get(1)?, text: r.get(2)?, ts: r.get(3)? })
        })
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    /// Erinnerungen, die zu dem passen, was er gerade sagt (für den Kontext eines Gesprächszugs).
    pub fn recall(&self, text: &str) -> String {
        let mut out = Vec::new();
        for e in self.search_episodes(text, 3) {
            out.push(format!("- Gespräch {}: {}", e.ts.get(..10).unwrap_or(""), e.summary));
        }
        for l in self.search_log(text, 3, 30) {
            let short: String = l.text.chars().take(200).collect();
            out.push(format!("- {} {}: {}", l.ts.get(..16).unwrap_or(""), l.role, short));
        }
        out.join("\n")
    }

    pub fn recent_log(&self, limit: usize) -> anyhow::Result<Vec<LogLine>> {
        let conn = self.db.conn();
        let mut stmt =
            conn.prepare("SELECT role, text, ts FROM conversation_log ORDER BY id DESC LIMIT ?1")?;
        let mut rows = stmt
            .query_map([limit as i64], |r| {
                Ok(LogLine {
                    role: r.get(0)?,
                    text: r.get(1)?,
                    ts: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// Text für den System-Prompt.
    pub fn summary_for_prompt(&self) -> String {
        let mut lines = Vec::new();
        let facts = self.facts().unwrap_or_default();
        if !facts.is_empty() {
            lines.push("Was du über ihn weißt (ID in Klammern):".to_string());
            let mut current = String::new();
            for f in &facts {
                if f.category != current {
                    current = f.category.clone();
                    lines.push(format!("[{current}]"));
                }
                lines.push(format!("- ({}) {}", f.id, f.content));
            }
        }
        let profile = self.profile().unwrap_or_default();
        if !profile.is_empty() {
            lines.push("Profil:".to_string());
            for (k, v) in profile.iter().filter(|(k, _)| !k.starts_with('_')) {
                lines.push(format!("- {k}: {v}"));
            }
        }
        let episodes = self.recent_episodes(5);
        if !episodes.is_empty() {
            lines.push("Letzte Gespräche (Zusammenfassungen):".to_string());
            for e in episodes {
                lines.push(format!("- {}: {}", e.ts.get(..16).unwrap_or(""), e.summary));
            }
        }
        let lists = crate::tools::lists::summary(self);
        if !lists.is_empty() {
            lines.push("Listen:".to_string());
            lines.push(lists);
        }
        if lines.is_empty() {
            "Du weißt noch nichts über ihn. Lerne ihn kennen.".to_string()
        } else {
            lines.join("\n")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Memory {
        Memory::new(Db::in_memory().unwrap())
    }

    #[test]
    fn episodes_and_recall() {
        let m = mem();
        m.log("Varo", "Setz die Nintendo Switch auf meine Wunschliste").unwrap();
        m.log("Nova", "Erledigt.").unwrap();
        let upto = m.log_since(0, 100).unwrap().last().unwrap().id;
        m.add_episode("Varo wünscht sich eine Nintendo Switch (auf die Wunschliste gesetzt).", upto, "2026-11-06T18:00:00").unwrap();
        assert_eq!(m.episodes_upto(), upto);
        assert_eq!(m.search_episodes("Was wollte ich mir wünschen? Switch", 3).len(), 1);
        assert_eq!(m.search_log("nintendo", 3, 0).len(), 1);
        assert!(m.recall("Wie war das mit der Switch?").contains("Gespräch 2026-11-06"));
        assert!(m.summary_for_prompt().contains("Letzte Gespräche"));
        assert!(fts_query("und oder\"").is_none());
    }

    #[test]
    fn remember_dedupes_and_forgets() {
        let m = mem();
        let a = m.remember("Varo trinkt gern Eistee", "vorlieben").unwrap();
        let b = m.remember("varo trinkt gern eistee", "").unwrap();
        assert_eq!(a, b);
        assert_eq!(m.facts().unwrap().len(), 1);
        assert!(m.forget(a).unwrap());
        assert!(!m.forget(a).unwrap());
        assert!(m.remember("   ", "x").is_err());
    }

    #[test]
    fn summary_hides_internal_profile() {
        let m = mem();
        assert!(m.summary_for_prompt().contains("noch nichts"));
        m.remember("Bruder heißt Leon", "personen").unwrap();
        m.set_profile("aktueller_fokus", "Nova bauen").unwrap();
        m.set_profile("_intern", "x").unwrap();
        let s = m.summary_for_prompt();
        assert!(s.contains("Bruder heißt Leon") && s.contains("Nova bauen"));
        assert!(!s.contains("_intern"));
        assert_eq!(m.get_profile("_intern").as_deref(), Some("x"));
    }

    #[test]
    fn recent_log_order() {
        let m = mem();
        for i in 0..5 {
            m.log("Varo", &format!("Satz {i}")).unwrap();
        }
        let r: Vec<_> = m
            .recent_log(3)
            .unwrap()
            .into_iter()
            .map(|l| l.text)
            .collect();
        assert_eq!(r, vec!["Satz 2", "Satz 3", "Satz 4"]);
    }

    #[test]
    fn search_finds() {
        let m = mem();
        m.remember("Mag Sushi", "essen").unwrap();
        assert_eq!(m.search("Sushi").unwrap().len(), 1);
        assert!(m.search("Pizza").unwrap().is_empty());
    }
}
