//! Значок в трее: список подключений под рукой, пока главное окно спрятано.
use crate::engine::{self, post, Msg};
use multirdp_core::profiles::Store;
use std::sync::Mutex;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let icon = app.default_window_icon().cloned().ok_or(tauri::Error::WindowNotFound)?;
    TrayIconBuilder::with_id("main")
        .icon(icon)
        .tooltip("MultiRDP")
        .menu(&menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" => show(app),
            "widget" => {
                let settings = {
                    let db = app.state::<Mutex<Store>>();
                    let mut db = db.lock().unwrap();
                    db.data.settings.widget ^= true;
                    let _ = db.save();
                    db.data.settings.clone()
                };
                let _ = app.emit("settings", settings);
                update(app);
            }
            "off" => drop(app.emit("off", ())),
            "quit" => post(Msg::Quit),
            id => {
                if let Some(id) = id.strip_prefix("go:") {
                    go(app, id);
                } else if let Some(id) = id.strip_prefix("set:") {
                    show(app);
                    let _ = app.emit("open-set", id);
                } else if let Some(id) = id.strip_prefix("all:") {
                    show(app);
                    let _ = app.emit("open-group", id);
                }
            }
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let status = engine::statuses();
    let (profiles, groups, sets, widget) = {
        let db = app.state::<Mutex<Store>>();
        let db = db.lock().unwrap();
        (db.data.profiles.clone(), db.data.groups.clone(), db.data.sets.clone(), db.data.settings.widget)
    };
    let item = |id: &str, text: &str, on: bool| MenuItem::with_id(app, id, text, on, None::<&str>);
    let line = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&item("open", "Открыть MultiRDP", true)?, &line()?])?;
    let entry = |p: &multirdp_core::profiles::Profile| {
        let state = match status.iter().find(|s| s.id == p.id).map(|s| s.phase) {
            Some("connected") => ": подключено",
            Some("connecting" | "waiting") => ": подключается",
            Some("password") => ": нужен пароль",
            _ => "",
        };
        // Одиночный & Windows приняла бы за подчёркивание буквы.
        item(&format!("go:{}", p.id), &format!("{}{state}", p.name.replace('&', "&&")), true)
    };
    if !sets.is_empty() {
        let sub = Submenu::with_id(app, "sets", "Открыть набор", true)?;
        for s in sets.iter().take(25) {
            sub.append(&item(&format!("set:{}", s.id), &s.name.replace('&', "&&"), true)?)?;
        }
        menu.append(&sub)?;
        menu.append(&line()?)?;
    }
    // Длинное меню не поместится на экран, остальное есть в окне.
    for p in profiles.iter().filter(|p| p.favorite).take(25) {
        menu.append(&entry(p)?)?;
    }
    if profiles.iter().any(|p| p.favorite) {
        menu.append(&line()?)?;
    }
    for p in profiles.iter().filter(|p| !p.favorite && !groups.iter().any(|g| g.id == p.group)).take(25) {
        menu.append(&entry(p)?)?;
    }
    for g in groups.iter().filter(|g| profiles.iter().any(|p| p.group == g.id)) {
        let sub = Submenu::with_id(app, format!("group:{}", g.id), g.name.replace('&', "&&"), true)?;
        for p in profiles.iter().filter(|p| p.group == g.id).take(25) {
            sub.append(&entry(p)?)?;
        }
        sub.append(&line()?)?;
        sub.append(&item(&format!("all:{}", g.id), "Подключить все", true)?)?;
        menu.append(&sub)?;
    }
    if !profiles.is_empty() {
        menu.append(&line()?)?;
    }
    menu.append(&CheckMenuItem::with_id(app, "widget", "Виджет на экране", true, widget, None::<&str>)?)?;
    menu.append(&item("off", "Отключить все", !status.is_empty())?)?;
    menu.append(&item("quit", "Выход", true)?)?;
    Ok(menu)
}

pub fn update(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("main") else { return };
    let up = engine::statuses().iter().filter(|s| s.phase == "connected").count();
    let _ = tray.set_tooltip(Some(if up == 0 { "MultiRDP".into() } else { format!("MultiRDP: подключено {up}") }));
    if let Ok(menu) = menu(app) {
        let _ = tray.set_menu(Some(menu));
    }
}

pub fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Окно спрятано, а Windows сейчас о чём-то спросит: вопрос без окна легко не заметить.
pub fn show_if_hidden(app: &AppHandle) {
    if app.get_webview_window("main").is_some_and(|w| !w.is_visible().unwrap_or(true)) {
        show(app);
    }
}

/// Переход к рабочему столу. Вынесенный открывается в своём окне, главное не трогаем.
pub fn go(app: &AppHandle, id: &str) {
    if engine::statuses().iter().any(|s| s.id == id && s.detached) {
        return post(Msg::Focus(id.into()));
    }
    show(app);
    let _ = app.emit("go", id);
}
