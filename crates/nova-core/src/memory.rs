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

#[derive(Clone)]
pub struct Memory {
    db: Db,
}

impl Memory {
    pub fn new(db: Db) -> Self {
        Self { db }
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
        self.db.conn().execute(
            "INSERT INTO conversation_log (role, text, ts) VALUES (?1, ?2, ?3)",
            params![role, text, now_iso()],
        )?;
        Ok(())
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
