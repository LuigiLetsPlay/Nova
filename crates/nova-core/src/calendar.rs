//! Novas eigener Kalender: Termine, Geburtstage, Erinnerungen – mit Wiederholungen.

use crate::db::{now_iso, Db};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use rusqlite::params;
use serde::Serialize;

pub const KINDS: [&str; 4] = ["termin", "geburtstag", "erinnerung", "aufgabe"];
pub const RECURRENCES: [&str; 5] = [
    "keine",
    "taeglich",
    "woechentlich",
    "monatlich",
    "jaehrlich",
];
/// Höchstens 30 Tage vorher erinnern.
pub const MAX_REMIND_MIN: i64 = 60 * 24 * 30;
/// Verpasste Erinnerungen (App war zu) bis 6 Stunden später nachholen.
pub fn grace() -> Duration {
    Duration::hours(6)
}

const WOCHENTAGE: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Event {
    pub id: i64,
    pub title: String,
    pub start: NaiveDateTime,
    pub kind: String,
    pub recurrence: String,
    pub remind_minutes_before: i64,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Occurrence {
    pub event_id: i64,
    pub title: String,
    pub start: NaiveDateTime,
    pub kind: String,
    pub recurrence: String,
    pub remind_minutes_before: i64,
    pub notes: String,
}

impl Occurrence {
    pub fn remind_at(&self) -> NaiveDateTime {
        self.start - Duration::minutes(self.remind_minutes_before)
    }

    pub fn describe(&self) -> String {
        let wd = WOCHENTAGE[self.start.weekday().num_days_from_monday() as usize];
        let mut s = format!(
            "[{}] {} {} – {} ({}",
            self.event_id,
            wd,
            self.start.format("%d.%m.%Y %H:%M"),
            self.title,
            self.kind
        );
        if self.recurrence != "keine" {
            s.push_str(&format!(", wiederholt {}", self.recurrence));
        }
        s.push(')');
        if !self.notes.is_empty() {
            s.push_str(&format!(" – {}", self.notes));
        }
        s
    }
}

/// Akzeptiert 2026-11-05T18:30, 2026-11-05 18:30, 2026-11-05T18:30:00 oder 2026-11-05.
pub fn parse_dt(value: &str) -> anyhow::Result<NaiveDateTime> {
    let v = value.trim().replacen(' ', "T", 1);
    for fmt in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(&v, fmt) {
            return Ok(dt.with_second(0).unwrap_or(dt));
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(&v, "%Y-%m-%d") {
        return Ok(d.and_time(NaiveTime::MIN));
    }
    anyhow::bail!("Ungültiges Datum '{value}' (erwartet z.B. 2026-11-07T15:00)")
}

fn fmt_dt(dt: &NaiveDateTime) -> String {
    dt.format("%Y-%m-%dT%H:%M").to_string()
}

fn add_months(dt: NaiveDateTime, months: i64) -> NaiveDateTime {
    let total = dt.month0() as i64 + months;
    let year = dt.year() + total.div_euclid(12) as i32;
    let month = total.rem_euclid(12) as u32 + 1;
    let mut day = dt.day();
    loop {
        if let Some(d) = NaiveDate::from_ymd_opt(year, month, day) {
            return d.and_time(dt.time());
        }
        day -= 1; // 31. -> letzter Tag des Monats, 29.02. -> 28.02.
    }
}

/// Alle Startzeitpunkte eines Eintrags im Bereich [lo, hi).
pub fn occurrence_starts(
    start: NaiveDateTime,
    recurrence: &str,
    lo: NaiveDateTime,
    hi: NaiveDateTime,
) -> Vec<NaiveDateTime> {
    let mut out = Vec::new();
    match recurrence {
        "taeglich" | "woechentlich" => {
            let step = Duration::days(if recurrence == "taeglich" { 1 } else { 7 });
            let mut current = if start >= lo {
                start
            } else {
                let diff = (lo - start).num_seconds();
                let s = step.num_seconds();
                start + Duration::seconds(((diff + s - 1) / s) * s)
            };
            while current < hi {
                out.push(current);
                current += step;
            }
        }
        "monatlich" | "jaehrlich" => {
            let months = if recurrence == "monatlich" { 1 } else { 12 };
            let diff = (lo.year() as i64 - start.year() as i64) * 12 + lo.month() as i64
                - start.month() as i64;
            let mut n = (diff / months - 1).max(0);
            loop {
                let current = add_months(start, n * months);
                if current >= hi {
                    break;
                }
                if current >= lo {
                    out.push(current);
                }
                n += 1;
            }
        }
        _ => {
            if start >= lo && start < hi {
                out.push(start);
            }
        }
    }
    out
}

#[derive(Debug, Default, Clone)]
pub struct NewEvent {
    pub title: String,
    pub start: String,
    pub kind: Option<String>,
    pub recurrence: Option<String>,
    pub remind_minutes_before: Option<i64>,
    pub notes: Option<String>,
}

#[derive(Clone)]
pub struct Calendar {
    db: Db,
}

impl Calendar {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub fn add(&self, e: NewEvent) -> anyhow::Result<i64> {
        let title = e.title.trim();
        anyhow::ensure!(!title.is_empty(), "Titel fehlt");
        let kind = e.kind.unwrap_or_else(|| "termin".into()).to_lowercase();
        anyhow::ensure!(
            KINDS.contains(&kind.as_str()),
            "Unbekannte Art '{kind}'. Erlaubt: {}",
            KINDS.join(", ")
        );
        let mut start = parse_dt(&e.start)?;
        let mut recurrence = e.recurrence.map(|r| r.to_lowercase());
        let mut remind = e.remind_minutes_before;
        if kind == "geburtstag" {
            recurrence.get_or_insert_with(|| "jaehrlich".into());
            if start.time() == NaiveTime::MIN {
                start = start.date().and_hms_opt(9, 0, 0).unwrap(); // Gratulieren um 9 Uhr
            }
            remind.get_or_insert(0);
        }
        let recurrence = recurrence.unwrap_or_else(|| "keine".into());
        anyhow::ensure!(
            RECURRENCES.contains(&recurrence.as_str()),
            "Unbekannte Wiederholung '{recurrence}'. Erlaubt: {}",
            RECURRENCES.join(", ")
        );
        let remind = remind.unwrap_or(15).clamp(0, MAX_REMIND_MIN);
        let conn = self.db.conn();
        conn.execute(
            "INSERT INTO events (title, start, kind, recurrence, remind_minutes_before, notes, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![title, fmt_dt(&start), kind, recurrence, remind, e.notes.unwrap_or_default(), now_iso()],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn delete(&self, id: i64) -> anyhow::Result<bool> {
        let conn = self.db.conn();
        conn.execute("DELETE FROM notified WHERE event_id = ?1", [id])?;
        Ok(conn.execute("DELETE FROM events WHERE id = ?1", [id])? > 0)
    }

    pub fn events(&self) -> anyhow::Result<Vec<Event>> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(
            "SELECT id, title, start, kind, recurrence, remind_minutes_before, notes FROM events ORDER BY start",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, title, start, kind, recurrence, remind, notes) = row?;
            let Ok(start) = parse_dt(&start) else {
                continue;
            };
            out.push(Event {
                id,
                title,
                start,
                kind,
                recurrence,
                remind_minutes_before: remind,
                notes,
            });
        }
        Ok(out)
    }

    pub fn find(&self, text: &str) -> anyhow::Result<Vec<Event>> {
        let needle = text.to_lowercase();
        Ok(self
            .events()?
            .into_iter()
            .filter(|e| e.title.to_lowercase().contains(&needle))
            .collect())
    }

    pub fn occurrences(
        &self,
        lo: NaiveDateTime,
        hi: NaiveDateTime,
    ) -> anyhow::Result<Vec<Occurrence>> {
        let mut out = Vec::new();
        for e in self.events()? {
            for start in occurrence_starts(e.start, &e.recurrence, lo, hi) {
                out.push(Occurrence {
                    event_id: e.id,
                    title: e.title.clone(),
                    start,
                    kind: e.kind.clone(),
                    recurrence: e.recurrence.clone(),
                    remind_minutes_before: e.remind_minutes_before,
                    notes: e.notes.clone(),
                });
            }
        }
        out.sort_by_key(|o| o.start);
        Ok(out)
    }

    pub fn upcoming(&self, now: NaiveDateTime, days: i64) -> anyhow::Result<Vec<Occurrence>> {
        self.occurrences(now, now + Duration::days(days))
    }

    /// Erinnerungen, die jetzt fällig und noch nicht gemeldet sind.
    pub fn due_reminders(&self, now: NaiveDateTime) -> anyhow::Result<Vec<Occurrence>> {
        let lo = now - grace();
        let hi = now + Duration::minutes(MAX_REMIND_MIN + 1);
        let mut due = Vec::new();
        for occ in self.occurrences(lo, hi)? {
            let at = occ.remind_at();
            if at <= now && now < at + grace() && !self.was_notified(&occ)? {
                due.push(occ);
            }
        }
        Ok(due)
    }

    pub fn mark_notified(&self, occ: &Occurrence) -> anyhow::Result<()> {
        self.db.conn().execute(
            "INSERT OR IGNORE INTO notified (event_id, occurrence) VALUES (?1, ?2)",
            params![occ.event_id, fmt_dt(&occ.start)],
        )?;
        Ok(())
    }

    fn was_notified(&self, occ: &Occurrence) -> anyhow::Result<bool> {
        let n: i64 = self.db.conn().query_row(
            "SELECT COUNT(*) FROM notified WHERE event_id = ?1 AND occurrence = ?2",
            params![occ.event_id, fmt_dt(&occ.start)],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cal() -> Calendar {
        Calendar::new(Db::in_memory().unwrap())
    }

    fn dt(s: &str) -> NaiveDateTime {
        parse_dt(s).unwrap()
    }

    fn ev(title: &str, start: &str) -> NewEvent {
        NewEvent {
            title: title.into(),
            start: start.into(),
            ..Default::default()
        }
    }

    #[test]
    fn single_reminder_once() {
        let c = cal();
        c.add(NewEvent {
            remind_minutes_before: Some(30),
            ..ev("Zahnarzt", "2026-11-10T14:00")
        })
        .unwrap();
        assert!(c.due_reminders(dt("2026-11-10T13:29")).unwrap().is_empty());
        let due = c.due_reminders(dt("2026-11-10T13:30")).unwrap();
        assert_eq!(due.len(), 1);
        c.mark_notified(&due[0]).unwrap();
        assert!(c.due_reminders(dt("2026-11-10T13:31")).unwrap().is_empty());
    }

    #[test]
    fn missed_reminder_caught_up_within_grace() {
        let c = cal();
        c.add(NewEvent {
            remind_minutes_before: Some(0),
            ..ev("Training", "2026-11-10T18:00")
        })
        .unwrap();
        assert_eq!(c.due_reminders(dt("2026-11-10T20:00")).unwrap().len(), 1);
        assert!(c.due_reminders(dt("2026-11-11T09:00")).unwrap().is_empty());
    }

    #[test]
    fn birthday_yearly_at_nine() {
        let c = cal();
        c.add(NewEvent {
            kind: Some("geburtstag".into()),
            ..ev("Mama", "1975-03-14")
        })
        .unwrap();
        let occ = c.occurrences(dt("2027-01-01"), dt("2028-12-31")).unwrap();
        let starts: Vec<_> = occ.iter().map(|o| o.start).collect();
        assert_eq!(starts, vec![dt("2027-03-14T09:00"), dt("2028-03-14T09:00")]);
        assert_eq!(c.due_reminders(dt("2027-03-14T09:05")).unwrap().len(), 1);
    }

    #[test]
    fn leap_day_birthday() {
        let c = cal();
        c.add(NewEvent {
            kind: Some("geburtstag".into()),
            ..ev("Lea", "2004-02-29")
        })
        .unwrap();
        let occ = c.occurrences(dt("2027-01-01"), dt("2027-12-31")).unwrap();
        assert_eq!(
            occ[0].start.date(),
            NaiveDate::from_ymd_opt(2027, 2, 28).unwrap()
        );
    }

    #[test]
    fn daily_weekly_monthly() {
        let c = cal();
        c.add(NewEvent {
            recurrence: Some("taeglich".into()),
            ..ev("Vitamine", "2026-11-01T08:00")
        })
        .unwrap();
        c.add(NewEvent {
            recurrence: Some("woechentlich".into()),
            ..ev("Stream", "2026-11-02T20:00")
        })
        .unwrap();
        c.add(NewEvent {
            recurrence: Some("monatlich".into()),
            ..ev("Miete", "2026-01-31T10:00")
        })
        .unwrap();
        let occ = c.occurrences(dt("2026-11-10"), dt("2026-11-17")).unwrap();
        assert_eq!(occ.iter().filter(|o| o.title == "Vitamine").count(), 7);
        let stream: Vec<_> = occ
            .iter()
            .filter(|o| o.title == "Stream")
            .map(|o| o.start)
            .collect();
        assert_eq!(stream, vec![dt("2026-11-16T20:00")]);
        let miete: Vec<_> = c
            .occurrences(dt("2026-02-01"), dt("2026-04-01"))
            .unwrap()
            .into_iter()
            .map(|o| o.start.date().to_string())
            .collect();
        assert_eq!(miete, vec!["2026-02-28", "2026-03-31"]);
    }

    #[test]
    fn invalid_input_and_delete() {
        let c = cal();
        assert!(c
            .add(NewEvent {
                kind: Some("party".into()),
                ..ev("x", "2026-01-01")
            })
            .is_err());
        assert!(c
            .add(NewEvent {
                recurrence: Some("stuendlich".into()),
                ..ev("x", "2026-01-01")
            })
            .is_err());
        assert!(c.add(ev("x", "kein datum")).is_err());
        let id = c.add(ev("Friseur", "2026-11-12 11:00")).unwrap();
        assert_eq!(c.find("fris").unwrap()[0].id, id);
        assert!(c.delete(id).unwrap());
        assert!(c.find("fris").unwrap().is_empty());
    }
}
