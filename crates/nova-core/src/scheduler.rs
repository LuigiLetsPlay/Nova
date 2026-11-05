//! Erinnerungen und eigene Vorschläge. Die App ruft `tick` regelmäßig auf.

use crate::calendar::Calendar;
use crate::memory::Memory;
use crate::settings::Settings;
use chrono::{Duration, NaiveDateTime, Timelike};
use serde::Serialize;

const WATER_LINES: [&str; 3] = [
    "Sir, kurze Erinnerung: Zeit für einen Schluck Wasser.",
    "Trinkpause, Sir. Dein Kopf wird es dir danken.",
    "Du hast eine Weile nichts getrunken. Ein Glas Wasser wäre jetzt gut.",
];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Notice {
    /// "termin", "geburtstag", "trinken" oder "gedanke"
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct TickResult {
    pub notices: Vec<Notice>,
    /// Nova soll jetzt selbst nachdenken (Claude fragen), ob es etwas zu sagen gibt.
    pub think: bool,
}

pub struct Scheduler {
    started: NaiveDateTime,
    last_water_note: Option<NaiveDateTime>,
    last_proactive: NaiveDateTime,
    water_index: usize,
}

impl Scheduler {
    pub fn new(now: NaiveDateTime) -> Self {
        Self {
            started: now,
            last_water_note: None,
            last_proactive: now,
            water_index: 0,
        }
    }

    pub fn tick(
        &mut self,
        now: NaiveDateTime,
        settings: &Settings,
        memory: &Memory,
        calendar: &Calendar,
        busy: bool,
    ) -> TickResult {
        let mut result = TickResult {
            notices: self.calendar_notices(now, calendar),
            think: false,
        };
        if settings.is_active_hour(now.hour()) {
            if let Some(n) = self.water_notice(now, settings, memory) {
                result.notices.push(n);
            }
            if result.notices.is_empty() && !busy && self.should_think(now, settings) {
                result.think = true;
            }
        }
        result
    }

    pub fn calendar_notices(&mut self, now: NaiveDateTime, calendar: &Calendar) -> Vec<Notice> {
        let mut out = Vec::new();
        for occ in calendar.due_reminders(now).unwrap_or_default() {
            let text = if occ.kind == "geburtstag" {
                format!(
                    "Sir, heute hat {} Geburtstag. Vergiss nicht zu gratulieren.",
                    occ.title
                )
            } else {
                let minutes = (occ.start - now).num_minutes();
                if minutes > 90 {
                    if occ.start.date() == now.date() {
                        format!(
                            "Erinnerung: {} um {} Uhr.",
                            occ.title,
                            occ.start.format("%H:%M")
                        )
                    } else {
                        format!(
                            "Erinnerung: {} am {} um {} Uhr.",
                            occ.title,
                            occ.start.format("%d.%m."),
                            occ.start.format("%H:%M")
                        )
                    }
                } else if minutes > 0 {
                    format!("Erinnerung: {} in {minutes} Minuten.", occ.title)
                } else {
                    format!("Erinnerung: {}, jetzt.", occ.title)
                }
            };
            let _ = calendar.mark_notified(&occ);
            out.push(Notice {
                kind: if occ.kind == "geburtstag" {
                    "geburtstag"
                } else {
                    "termin"
                }
                .into(),
                text,
            });
        }
        out
    }

    pub fn water_notice(
        &mut self,
        now: NaiveDateTime,
        settings: &Settings,
        memory: &Memory,
    ) -> Option<Notice> {
        if settings.water_interval_min <= 0 {
            return None;
        }
        let last_drink = memory
            .get_profile("_letztes_trinken")
            .and_then(|s| NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M:%S").ok());
        let reference = [Some(self.started), last_drink, self.last_water_note]
            .into_iter()
            .flatten()
            .max()?;
        if now - reference >= Duration::minutes(settings.water_interval_min) {
            self.last_water_note = Some(now);
            let text = WATER_LINES[self.water_index % WATER_LINES.len()].to_string();
            self.water_index += 1;
            return Some(Notice {
                kind: "trinken".into(),
                text,
            });
        }
        None
    }

    fn should_think(&mut self, now: NaiveDateTime, settings: &Settings) -> bool {
        if settings.proactive_interval_min <= 0 {
            return false;
        }
        if now - self.last_proactive >= Duration::minutes(settings.proactive_interval_min) {
            self.last_proactive = now;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{parse_dt, NewEvent};
    use crate::db::Db;

    fn setup() -> (Settings, Memory, Calendar) {
        let db = Db::in_memory().unwrap();
        let s = Settings {
            water_interval_min: 60,
            proactive_interval_min: 30,
            ..Default::default()
        };
        (s, Memory::new(db.clone()), Calendar::new(db))
    }

    fn dt(s: &str) -> NaiveDateTime {
        parse_dt(s).unwrap()
    }

    #[test]
    fn water_interval_and_reset_by_drinking() {
        let (s, m, _) = setup();
        let mut sch = Scheduler::new(dt("2026-11-05T10:00"));
        assert!(sch.water_notice(dt("2026-11-05T10:30"), &s, &m).is_none());
        assert!(sch.water_notice(dt("2026-11-05T11:01"), &s, &m).is_some());
        assert!(sch.water_notice(dt("2026-11-05T11:30"), &s, &m).is_none());
        m.set_profile("_letztes_trinken", "2026-11-05T11:40:00")
            .unwrap();
        assert!(sch.water_notice(dt("2026-11-05T12:30"), &s, &m).is_none());
        assert!(sch.water_notice(dt("2026-11-05T12:41"), &s, &m).is_some());
    }

    #[test]
    fn quiet_hours() {
        let (s, m, c) = setup();
        let mut sch = Scheduler::new(dt("2026-11-05T01:00"));
        assert_eq!(
            sch.tick(dt("2026-11-05T03:00"), &s, &m, &c, false),
            TickResult::default()
        );
    }

    #[test]
    fn calendar_once_and_birthday() {
        let (_, _, c) = setup();
        c.add(NewEvent {
            title: "Meeting".into(),
            start: "2026-11-10T14:00".into(),
            remind_minutes_before: Some(10),
            ..Default::default()
        })
        .unwrap();
        c.add(NewEvent {
            title: "Mama".into(),
            start: "1975-03-14".into(),
            kind: Some("geburtstag".into()),
            ..Default::default()
        })
        .unwrap();
        let mut sch = Scheduler::new(dt("2026-11-10T08:00"));
        let n = sch.calendar_notices(dt("2026-11-10T13:50"), &c);
        assert_eq!(n[0].text, "Erinnerung: Meeting in 10 Minuten.");
        assert!(sch.calendar_notices(dt("2026-11-10T13:51"), &c).is_empty());
        let b = sch.calendar_notices(dt("2027-03-14T09:00"), &c);
        assert!(b[0].text.contains("Mama Geburtstag"));
    }

    #[test]
    fn think_interval_and_busy() {
        let (mut s, m, c) = setup();
        s.water_interval_min = 0;
        let mut sch = Scheduler::new(dt("2026-11-05T10:00"));
        assert!(!sch.tick(dt("2026-11-05T10:10"), &s, &m, &c, false).think);
        assert!(sch.tick(dt("2026-11-05T10:31"), &s, &m, &c, false).think);
        assert!(!sch.tick(dt("2026-11-05T10:40"), &s, &m, &c, false).think);
        assert!(!sch.tick(dt("2026-11-05T11:10"), &s, &m, &c, true).think);
    }
}
