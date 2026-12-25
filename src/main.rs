#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod control;
mod engine;
mod hint;
mod input;
mod updates;

use engine::{post, Layout, Msg};
use multirdp_core::{
    profiles::{Profile, Settings, Store},
    rdpfile, secrets,
};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Manager, State, WindowEvent};

type Db<'a> = State<'a, Mutex<Store>>;
type Res<T> = Result<T, String>;

#[derive(Serialize)]
struct Item {
    #[serde(flatten)]
    profile: Profile,
    saved: bool,
}

#[derive(Serialize)]
struct Snapshot {
    profiles: Vec<Item>,
    settings: Settings,
    open: Vec<String>,
    version: &'static str,
}

fn save(db: &Store) -> Res<()> {
    db.save().map_err(|e| format!("Не удалось сохранить настройки: {e}"))
}

#[tauri::command]
fn snapshot(db: Db) -> Snapshot {
    let db = db.lock().unwrap();
    let item = |p: &Profile| Item { saved: secrets::load(&p.id).is_some(), profile: p.clone() };
    Snapshot {
        profiles: db.data.profiles.iter().map(item).collect(),
        settings: db.data.settings.clone(),
        open: db.data.open.clone(),
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// `password`: None оставляет сохранённый, пустая строка удаляет его.
#[tauri::command]
fn save_profile(db: Db, profile: Profile, password: Option<String>) -> Res<String> {
    let profile = profile.tidy()?;
    let user = profile.user.clone();
    let mut db = db.lock().unwrap();
    let id = db.put(profile);
    save(&db)?;
    match password.as_deref() {
        None => {}
        Some("") => secrets::forget(&id),
        Some(p) => secrets::save(&id, &user, p).map_err(|e| format!("Windows не сохранила пароль: {}", e.message()))?,
    }
    Ok(id)
}

#[tauri::command]
fn remove_profile(db: Db, id: String) -> Res<()> {
    post(Msg::Close(id.clone()));
    secrets::forget(&id);
    let mut db = db.lock().unwrap();
    db.data.profiles.retain(|p| p.id != id);
    db.data.open.retain(|x| *x != id);
    save(&db)
}

#[tauri::command]
fn reorder(db: Db, ids: Vec<String>) -> Res<()> {
    let mut db = db.lock().unwrap();
    db.reorder(&ids);
    save(&db)
}

#[tauri::command]
fn save_settings(db: Db, settings: Settings) -> Res<()> {
    post(Msg::Hotkeys(settings.hotkeys));
    let mut db = db.lock().unwrap();
    db.data.settings = settings;
    save(&db)
}

/// Открывает файлы .rdp и возвращает, сколько подключений добавлено.
#[tauri::command]
async fn import_rdp(db: Db<'_>) -> Res<usize> {
    let files = rfd::AsyncFileDialog::new().add_filter("Подключения RDP", &["rdp"]).pick_files().await;
    let mut added = 0;
    for file in files.unwrap_or_default() {
        let path = file.path();
        let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let Some(mut p) = std::fs::read(path).ok().and_then(|raw| rdpfile::parse(&raw, &title)) else { continue };
        let mut db = db.lock().unwrap();
        p.hue = (db.data.profiles.len() % 6) as u8;
        db.put(p);
        save(&db)?;
        added += 1;
    }
    Ok(added)
}

#[tauri::command]
fn open(db: Db, id: String) -> Res<()> {
    let mut db = db.lock().unwrap();
    let profile = db.profile(&id).cloned().ok_or("Подключение не найдено")?;
    if !db.data.open.contains(&id) {
        db.data.open.push(id.clone());
        save(&db)?;
    }
    post(Msg::Open { profile, password: secrets::load(&id), grab_keys: db.data.settings.grab_keys });
    Ok(())
}

#[tauri::command]
fn close(db: Db, id: String) -> Res<()> {
    post(Msg::Close(id.clone()));
    let mut db = db.lock().unwrap();
    db.data.open.retain(|x| *x != id);
    save(&db)
}

#[tauri::command]
fn password(db: Db, id: String, user: String, password: String, remember: bool) -> Res<()> {
    let mut db = db.lock().unwrap();
    let mut profile = db.profile(&id).cloned().ok_or("Подключение не найдено")?;
    let grab_keys = db.data.settings.grab_keys;
    if profile.user != user {
        profile.user = user.clone();
        profile = profile.tidy()?;
        db.put(profile.clone());
        save(&db)?;
        post(Msg::Open { profile, password: Some(password.clone()), grab_keys });
    } else {
        post(Msg::Password(id.clone(), password.clone()));
    }
    if remember {
        secrets::save(&id, &user, &password).map_err(|e| format!("Windows не сохранила пароль: {}", e.message()))?;
    }
    Ok(())
}

#[tauri::command]
fn act(id: String, what: String) {
    post(match what.as_str() {
        "retry" => Msg::Retry(id),
        "focus" => Msg::Focus(id),
        "detach" => Msg::Detach(id),
        "attach" => Msg::Attach(id),
        "cad" => Msg::CtrlAltDel(id),
        _ => return,
    });
}

#[tauri::command]
fn layout(layout: Layout) {
    post(Msg::Layout(layout));
}

#[tauri::command]
fn fullscreen(window: tauri::WebviewWindow, on: bool) -> Res<()> {
    post(Msg::Full(on));
    window.set_fullscreen(on).map_err(|e| e.to_string())
}

/// Открывает в браузере только наши страницы: адреса страница не передаёт.
#[tauri::command]
fn open_link(what: &str) {
    use windows::{core::{w, HSTRING}, Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL}};
    let tail = match what { "releases" => "/releases", "issues" => "/issues", _ => "" };
    let url = HSTRING::from(format!("https://github.com/EvhenKorolov/multirdp{tail}"));
    unsafe { ShellExecuteW(None, w!("open"), &url, None, None, SW_SHOWNORMAL) };
}

/// Страница нарисована: показываем окно без белой вспышки.
#[tauri::command]
fn ready(window: tauri::WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let dir = match std::env::var_os("MULTIRDP_DATA") {
                Some(dir) => PathBuf::from(dir),
                None => app.path().app_config_dir()?,
            };
            let store = Store::load(dir.join("data.json"));
            let window = app.get_webview_window("main").ok_or("нет главного окна")?;
            engine::start(app.handle().clone(), window.hwnd()?, store.data.settings.hotkeys)?;
            app.manage(Mutex::new(store));
            let handle = app.handle().clone();
            std::thread::spawn(move || updates::run(handle));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if window.label() == "hint" {
                    let _ = window.hide();
                } else {
                    post(Msg::Quit);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot, save_profile, remove_profile, reorder, save_settings, import_rdp, open, close, password, act,
            layout, fullscreen, ready, open_link, updates::check_update, updates::install_update,
            hint::hint_list, hint::hint_password, hint::hint_copy, hint::hint_size, hint::hint_close
        ])
        .run(tauri::generate_context!())
        .expect("не удалось запустить приложение");
}
