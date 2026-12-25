//! Подключения и настройки в одном файле. Паролей в нём нет.
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub gateway: String,
    pub hue: u8,
    pub clipboard: bool,
    pub drives: bool,
    pub printers: bool,
    /// local, remote, off
    pub audio: String,
    /// ask, strict, never
    pub verify: String,
    pub admin: bool,
    pub autostart: bool,
    /// Канал в единицы килобайт в секунду: экономим трафик и ждём дольше.
    pub slow: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            id: String::new(),
            name: String::new(),
            host: String::new(),
            port: 3389,
            user: String::new(),
            gateway: String::new(),
            hue: 0,
            clipboard: true,
            drives: false,
            printers: false,
            audio: "local".into(),
            verify: "ask".into(),
            admin: false,
            autostart: false,
            slow: false,
        }
    }
}

impl Profile {
    /// Приводит ввод в порядок: «host:3390» в адресе, пустое имя, нулевой порт.
    pub fn tidy(mut self) -> Result<Self, String> {
        let (host, port) = split_host(self.host.trim());
        self.host = host;
        if let Some(port) = port {
            self.port = port;
        }
        if self.port == 0 {
            self.port = 3389;
        }
        self.user = self.user.trim().into();
        self.gateway = self.gateway.trim().into();
        self.name = self.name.trim().into();
        if self.host.is_empty() {
            return Err("Укажите адрес компьютера".into());
        }
        if self.host.contains(char::is_whitespace) {
            return Err("В адресе не должно быть пробелов".into());
        }
        if self.name.is_empty() {
            self.name = self.host.clone();
        }
        Ok(self)
    }

    /// Логин «DOMAIN\user» делится на домен и имя, «user@domain» остаётся целым.
    pub fn login(&self) -> (&str, &str) {
        self.user.split_once('\\').unwrap_or(("", &self.user))
    }

    /// Куда стучаться, чтобы понять, есть ли связь.
    pub fn probe_target(&self) -> (String, u16) {
        if self.gateway.is_empty() {
            (self.host.clone(), self.port)
        } else {
            let (host, port) = split_host(&self.gateway);
            (host, port.unwrap_or(443))
        }
    }
}

/// «host», «host:port», «[v6]:port», «v6».
pub fn split_host(s: &str) -> (String, Option<u16>) {
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            return (host.into(), tail.strip_prefix(':').and_then(|p| p.parse().ok()));
        }
    }
    match s.split_once(':') {
        Some((host, port)) if !port.contains(':') => match port.parse() {
            Ok(port) => (host.into(), Some(port)),
            Err(_) => (s.into(), None),
        },
        _ => (s.into(), None),
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    /// auto, dark, light
    pub theme: String,
    pub restore: bool,
    pub hotkeys: bool,
    /// Alt+Tab и Win уходят на удалённый компьютер.
    pub grab_keys: bool,
    pub rail: bool,
    pub tiles: bool,
    /// Проверять обновления и ставить их, когда программа не нужна.
    pub auto_update: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { theme: "auto".into(), restore: true, hotkeys: true, grab_keys: false, rail: false, tiles: false, auto_update: true }
    }
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Data {
    pub profiles: Vec<Profile>,
    pub settings: Settings,
    /// Что было открыто при выходе.
    pub open: Vec<String>,
}

pub struct Store {
    path: PathBuf,
    pub data: Data,
}

impl Store {
    pub fn load(path: PathBuf) -> Store {
        let data = match fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw).unwrap_or_else(|_| {
                // Повреждённый файл не затираем: первая же запись потеряла бы список.
                let _ = fs::rename(&path, path.with_extension("broken.json"));
                Data::default()
            }),
            Err(_) => Data::default(),
        };
        Store { path, data }
    }

    /// Запись через временный файл: сбой питания не оставит половину списка.
    pub fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&self.data)?)?;
        fs::rename(&tmp, &self.path)
    }

    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.data.profiles.iter().find(|p| p.id == id)
    }

    /// Добавляет или заменяет профиль и возвращает его id.
    pub fn put(&mut self, mut p: Profile) -> String {
        if p.id.is_empty() {
            let mut n = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis());
            while self.profile(&format!("{n:x}")).is_some() {
                n += 1;
            }
            p.id = format!("{n:x}");
        }
        let id = p.id.clone();
        match self.data.profiles.iter_mut().find(|x| x.id == id) {
            Some(old) => *old = p,
            None => self.data.profiles.push(p),
        }
        id
    }

    pub fn reorder(&mut self, ids: &[String]) {
        let place = |p: &Profile| ids.iter().position(|id| *id == p.id).unwrap_or(usize::MAX);
        self.data.profiles.sort_by_key(place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(host: &str) -> Profile {
        Profile { host: host.into(), ..Default::default() }
    }

    #[test]
    fn changelog_has_this_version() {
        let first = include_str!("../ui/changelog.js").split("version: '").nth(1).unwrap_or("");
        assert!(first.starts_with(concat!(env!("CARGO_PKG_VERSION"), "'")), "добавьте запись в ui/changelog.js");
    }

    #[test]
    fn host_forms() {
        assert_eq!(split_host("srv"), ("srv".into(), None));
        assert_eq!(split_host("srv:3390"), ("srv".into(), Some(3390)));
        assert_eq!(split_host("[fe80::1]:3390"), ("fe80::1".into(), Some(3390)));
        assert_eq!(split_host("fe80::1"), ("fe80::1".into(), None));
    }

    #[test]
    fn tidy_fills_gaps_and_rejects_garbage() {
        let p = at(" srv.local:3390 ").tidy().unwrap();
        assert_eq!((p.name.as_str(), p.host.as_str(), p.port), ("srv.local", "srv.local", 3390));
        assert!(at("  ").tidy().is_err());
        assert!(at("a b").tidy().is_err());
    }

    #[test]
    fn login_and_probe() {
        let mut p = at("srv");
        p.user = r"CORP\ivan".into();
        assert_eq!(p.login(), ("CORP", "ivan"));
        p.user = "ivan@corp.ua".into();
        assert_eq!(p.login(), ("", "ivan@corp.ua"));
        assert_eq!(p.probe_target(), ("srv".into(), 3389));
        p.gateway = "gw.corp.ua".into();
        assert_eq!(p.probe_target(), ("gw.corp.ua".into(), 443));
    }

    #[test]
    fn store_survives_restart_and_corruption() {
        let dir = std::env::temp_dir().join(format!("multirdp-test-{}", std::process::id()));
        let path = dir.join("data.json");
        let mut s = Store::load(path.clone());
        let a = s.put(at("a"));
        let b = s.put(at("b"));
        assert_ne!(a, b);
        s.reorder(&[b.clone(), a.clone()]);
        s.save().unwrap();
        let s = Store::load(path.clone());
        assert_eq!(s.data.profiles.iter().map(|p| p.host.as_str()).collect::<Vec<_>>(), ["b", "a"]);

        fs::write(&path, "{oops").unwrap();
        assert!(Store::load(path.clone()).data.profiles.is_empty());
        assert_eq!(fs::read_to_string(dir.join("data.broken.json")).unwrap(), "{oops");
        fs::remove_dir_all(dir).unwrap();
    }
}
