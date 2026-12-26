//! Журнал подключений: когда вошли, сколько работали и почему оборвалось. Одна запись на строку.
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

const KEEP: usize = 500;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// Начало, секунды с 1970 года.
    pub at: u64,
    /// Когда закончилось. None, если стол ещё открыт или программа закрылась внезапно.
    pub end: Option<u64>,
    /// Стол открылся. Иначе это неудачная попытка.
    pub up: bool,
    /// Чем закончилось.
    pub why: String,
    /// Сколько одинаковых неудач подряд.
    pub times: u32,
}

pub struct Journal {
    path: PathBuf,
    entries: Vec<Entry>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Journal {
    pub fn load(path: PathBuf) -> Journal {
        let raw = fs::read_to_string(&path).unwrap_or_default();
        let mut entries: Vec<Entry> = raw.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        // Программу закрыли внезапно: когда оборвалось, уже не узнать.
        for e in entries.iter_mut().filter(|e| e.up && e.end.is_none() && e.why.is_empty()) {
            e.why = "Программа закрылась, время конца неизвестно".into();
        }
        Journal { path, entries }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn up(&mut self, id: &str, name: &str) {
        self.entries.push(Entry { id: id.into(), name: name.into(), at: now(), up: true, times: 1, ..Default::default() });
        self.save();
    }

    pub fn down(&mut self, id: &str, why: &str) {
        if let Some(e) = self.entries.iter_mut().rev().find(|e| e.id == id && e.up && e.end.is_none() && e.why.is_empty()) {
            (e.end, e.why) = (Some(now()), why.into());
            self.save();
        }
    }

    /// Программа закрывается: заканчиваем все открытые записи.
    pub fn close(&mut self) {
        for e in self.entries.iter_mut().filter(|e| e.up && e.end.is_none() && e.why.is_empty()) {
            (e.end, e.why) = (Some(now()), "Программа закрыта".into());
        }
        self.save();
    }

    /// Неудачная попытка. Повторы с той же причиной складываются в одну запись.
    pub fn failed(&mut self, id: &str, name: &str, why: &str) {
        match self.entries.iter_mut().rev().find(|e| e.id == id) {
            Some(e) if !e.up && e.why == why => {
                e.end = Some(now());
                e.times += 1;
            }
            _ => self.entries.push(Entry { id: id.into(), name: name.into(), at: now(), end: Some(now()), up: false, why: why.into(), times: 1 }),
        }
        self.save();
    }

    pub fn clear(&mut self) {
        // Открытые столы остаются: их конец ещё впереди.
        self.entries.retain(|e| e.up && e.end.is_none() && e.why.is_empty());
        self.save();
    }

    fn save(&mut self) {
        let extra = self.entries.len().saturating_sub(KEEP);
        self.entries.drain(..extra);
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                fs::create_dir_all(dir)?;
            }
            let tmp = self.path.with_extension("tmp");
            let mut f = fs::File::create(&tmp)?;
            let lines: Vec<String> = self.entries.iter().filter_map(|e| serde_json::to_string(e).ok()).collect();
            f.write_all((lines.join("\n") + "\n").as_bytes())?;
            drop(f);
            fs::rename(&tmp, &self.path)
        };
        // Журнал не повод мешать работе: не записался, значит не записался.
        let _ = write();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_sessions_and_folds_failures() {
        let dir = std::env::temp_dir().join(format!("multirdp-journal-{}", std::process::id()));
        let path = dir.join("journal.jsonl");
        let mut j = Journal::load(path.clone());
        j.failed("a", "A", "Сервер не отвечает");
        j.failed("b", "B", "Сервер не отвечает");
        j.failed("a", "A", "Сервер не отвечает");
        j.failed("a", "A", "Другое");
        j.up("a", "A");
        j.up("b", "B");
        j.down("a", "Вы отключились");
        j.down("a", "Второй раз не считается");
        let seen: Vec<_> = j.entries().iter().map(|e| (e.id.as_str(), e.up, e.times, e.end.is_some())).collect();
        assert_eq!(seen, [("a", false, 2, true), ("b", false, 1, true), ("a", false, 1, true), ("a", true, 1, true), ("b", true, 1, false)]);
        assert_eq!(j.entries()[3].why, "Вы отключились");

        // Стол «b» был открыт, когда программа пропала.
        let mut j = Journal::load(path.clone());
        assert!(j.entries()[4].end.is_none() && !j.entries()[4].why.is_empty());
        j.up("b", "B");
        j.clear();
        assert_eq!(j.entries().len(), 1);
        for i in 0..KEEP + 20 {
            j.failed("c", "C", &i.to_string());
        }
        assert_eq!(Journal::load(path).entries().len(), KEEP);
        fs::remove_dir_all(dir).unwrap();
    }
}
