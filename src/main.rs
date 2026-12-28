#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bar;
mod control;
mod engine;
mod glass;
mod hint;
mod input;
mod jump;
mod notify;
mod pane;
mod screens;
mod startup;
mod tray;
mod updates;
mod wallpaper;
mod widget;

use engine::{post, Layout, Msg, To};
use multirdp_core::{
    journal::{Entry, Journal},
    profiles::{Backup, Group, Profile, Set, Settings, Spot, Store},
    rdpfile, secrets,
};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

type Db<'a> = State<'a, Mutex<Store>>;
type Res<T> = Result<T, String>;

#[derive(Serialize)]
struct Item {
    #[serde(flatten)]
    profile: Profile,
    /// Есть пароль: свой или группы.
    saved: bool,
    /// Логин, под которым идёт подключение.
    login: String,
    /// Логин и пароль берутся у группы.
    inherits: bool,
}

#[derive(Serialize)]
struct GroupItem {
    #[serde(flatten)]
    group: Group,
    saved: bool,
}

#[derive(Serialize)]
struct Snapshot {
    profiles: Vec<Item>,
    groups: Vec<GroupItem>,
    sets: Vec<Set>,
    spots: std::collections::HashMap<String, Spot>,
    settings: Settings,
    /// Клавиши быстрого перехода свободны.
    jump_ready: bool,
    open: Vec<String>,
    version: &'static str,
}

fn group_vault(id: &str) -> String {
    format!("group-{id}")
}

/// Под каким именем лежит пароль этого подключения: своим или группы.
fn vault(db: &Store, p: &Profile) -> String {
    db.login_group(p).map_or(p.id.clone(), |g| group_vault(&g.id))
}

/// Подключения изменились: трей и виджет показывают тот же список.
fn listed(app: &AppHandle) {
    tray::update(app);
    let _ = app.emit("profiles", ());
}

fn save(db: &Store) -> Res<()> {
    db.save().map_err(|e| format!("Не удалось сохранить настройки: {e}"))
}

#[tauri::command]
fn snapshot(db: Db) -> Snapshot {
    let db = db.lock().unwrap();
    let item = |p: &Profile| Item {
        saved: secrets::load(&vault(&db, p)).is_some(),
        login: db.resolved(p).user,
        inherits: db.login_group(p).is_some(),
        profile: p.clone(),
    };
    let group = |g: &Group| GroupItem { saved: secrets::load(&group_vault(&g.id)).is_some(), group: g.clone() };
    Snapshot {
        profiles: db.data.profiles.iter().map(item).collect(),
        groups: db.data.groups.iter().map(group).collect(),
        sets: db.data.sets.clone(),
        spots: db.data.spots.clone(),
        settings: db.data.settings.clone(),
        jump_ready: jump::ready(),
        open: db.data.open.clone(),
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// `password`: None оставляет сохранённый, пустая строка удаляет его.
#[tauri::command]
fn save_profile(app: AppHandle, db: Db, profile: Profile, password: Option<String>) -> Res<String> {
    let profile = profile.tidy()?;
    let user = profile.user.clone();
    let mut db = db.lock().unwrap();
    let id = db.put(profile.clone());
    save(&db)?;
    // Свой пароль вместе с логином группы был бы чужой парой и заблокировал бы запись.
    let inherits = db.login_group(&profile).is_some();
    drop(db);
    post(Msg::Look(id.clone(), profile.name, profile.mark));
    listed(&app);
    match password.as_deref() {
        _ if inherits => secrets::forget(&id),
        None => {}
        Some("") => secrets::forget(&id),
        Some(p) => secrets::save(&id, &user, p).map_err(|e| format!("Windows не сохранила пароль: {}", e.message()))?,
    }
    Ok(id)
}

#[tauri::command]
fn save_group(app: AppHandle, db: Db, group: Group, password: Option<String>) -> Res<String> {
    let mut db = db.lock().unwrap();
    let id = db.put_group(group)?;
    save(&db)?;
    let members: Vec<_> = db.data.profiles.iter().filter(|p| p.group == id && db.login_group(p).is_some()).map(|p| p.id.clone()).collect();
    let user = db.data.groups.iter().find(|g| g.id == id).map(|g| g.user.clone()).unwrap_or_default();
    drop(db);
    members.iter().for_each(|m| secrets::forget(m));
    listed(&app);
    match password.as_deref() {
        None => {}
        Some("") => secrets::forget(&group_vault(&id)),
        Some(p) => secrets::save(&group_vault(&id), &user, p).map_err(|e| format!("Windows не сохранила пароль: {}", e.message()))?,
    }
    Ok(id)
}

#[tauri::command]
fn remove_group(app: AppHandle, db: Db, id: String) -> Res<()> {
    secrets::forget(&group_vault(&id));
    let mut db = db.lock().unwrap();
    db.remove_group(&id);
    save(&db)?;
    drop(db);
    listed(&app);
    Ok(())
}

#[tauri::command]
fn save_set(app: AppHandle, db: Db, set: Set) -> Res<String> {
    let mut db = db.lock().unwrap();
    let id = db.put_set(set)?;
    save(&db)?;
    drop(db);
    listed(&app);
    Ok(id)
}

#[tauri::command]
fn remove_set(app: AppHandle, db: Db, id: String) -> Res<()> {
    let mut db = db.lock().unwrap();
    db.data.sets.retain(|s| s.id != id);
    save(&db)?;
    drop(db);
    listed(&app);
    Ok(())
}

/// Открывает набор из трея или быстрого перехода.
#[tauri::command]
fn go_set(app: AppHandle, id: String) {
    tray::show(&app);
    let _ = app.emit("open-set", id);
}

#[tauri::command]
fn remove_profile(app: AppHandle, db: Db, id: String) -> Res<()> {
    post(Msg::Close(id.clone()));
    secrets::forget(&id);
    let mut db = db.lock().unwrap();
    db.remove(&id);
    save(&db)?;
    drop(db);
    listed(&app);
    Ok(())
}

#[tauri::command]
fn reorder(app: AppHandle, db: Db, ids: Vec<String>) -> Res<()> {
    let mut db = db.lock().unwrap();
    db.reorder(&ids);
    save(&db)?;
    drop(db);
    listed(&app);
    Ok(())
}

#[tauri::command]
fn save_settings(app: AppHandle, db: Db, settings: Settings) -> Res<()> {
    post(Msg::Hotkeys(settings.hotkeys));
    post(Msg::Jump(settings.jump));
    post(Msg::Pin(settings.bar_pin));
    let mut db = db.lock().unwrap();
    db.data.settings = settings.clone();
    save(&db)?;
    drop(db);
    tray::update(&app);
    let _ = app.emit("settings", settings);
    Ok(())
}

#[tauri::command]
fn autostart() -> bool {
    startup::enabled(startup::NAME)
}

#[tauri::command]
fn set_autostart(on: bool) -> Res<()> {
    startup::set(startup::NAME, on).map_err(|e| format!("Windows не сохранила автозапуск: {}", e.message()))
}

/// Переход к рабочему столу из виджета.
#[tauri::command]
fn go(app: AppHandle, id: String) {
    tray::go(&app, &id);
}

#[tauri::command]
fn hide(window: tauri::WebviewWindow) {
    let _ = window.hide();
}

/// Открывает файлы .rdp и возвращает, сколько подключений добавлено.
#[tauri::command]
async fn import_rdp(app: AppHandle, db: Db<'_>) -> Res<usize> {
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
    listed(&app);
    Ok(added)
}

/// Сохраняет подключения, группы и настройки в файл. Паролей в нём нет.
#[tauri::command]
async fn export_settings(db: Db<'_>) -> Res<bool> {
    let text = serde_json::to_vec_pretty(&db.lock().unwrap().backup()).map_err(|e| e.to_string())?;
    let dialog = rfd::AsyncFileDialog::new().add_filter("Копия настроек MultiRDP", &["json"]).set_file_name("MultiRDP.json");
    let Some(file) = dialog.save_file().await else { return Ok(false) };
    std::fs::write(file.path(), text).map_err(|e| format!("Не удалось записать файл: {e}"))?;
    Ok(true)
}

/// Возвращает, сколько подключений добавлено. None: файл не выбран.
#[tauri::command]
async fn import_settings(app: AppHandle, db: Db<'_>) -> Res<Option<usize>> {
    let dialog = rfd::AsyncFileDialog::new().add_filter("Копия настроек MultiRDP", &["json"]);
    let Some(file) = dialog.pick_file().await else { return Ok(None) };
    let raw = std::fs::read(file.path()).map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
    let copy: Backup = serde_json::from_slice(&raw).map_err(|_| "Это не копия настроек MultiRDP")?;
    let mut db = db.lock().unwrap();
    let added = db.restore(copy)?;
    save(&db)?;
    let settings = db.data.settings.clone();
    drop(db);
    post(Msg::Hotkeys(settings.hotkeys));
    post(Msg::Jump(settings.jump));
    post(Msg::Pin(settings.bar_pin));
    let _ = app.emit("settings", settings);
    listed(&app);
    Ok(Some(added))
}

#[tauri::command]
fn journal(journal: State<Mutex<Journal>>) -> Vec<Entry> {
    journal.lock().unwrap().entries().to_vec()
}

#[tauri::command]
fn clear_journal(journal: State<Mutex<Journal>>) {
    journal.lock().unwrap().clear();
}

/// Где установлена MultiVPN.
fn vpn_path() -> Option<PathBuf> {
    use windows::{core::w, Win32::System::Registry::*};
    let mut buf = [0u16; 520];
    let mut size = size_of_val(&buf) as u32;
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\MultiVPN");
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("InstallLocation"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
    let dir = String::from_utf16_lossy(buf.split(|c| *c == 0).next().unwrap_or_default());
    Some(PathBuf::from(dir.trim_matches('"')).join("MultiVPN.exe")).filter(|p| p.is_file())
}

#[tauri::command]
fn has_vpn() -> bool {
    vpn_path().is_some()
}

/// Открывает окно MultiVPN. Если она уже запущена, покажет себя сама.
#[tauri::command]
fn open_vpn() -> Res<()> {
    let path = vpn_path().ok_or("MultiVPN не установлена")?;
    std::process::Command::new(path).spawn().map(drop).map_err(|e| format!("MultiVPN не запустилась: {e}"))
}

#[tauri::command]
fn open(db: Db, id: String) -> Res<()> {
    let mut db = db.lock().unwrap();
    let profile = db.profile(&id).cloned().ok_or("Подключение не найдено")?;
    if !db.data.open.contains(&id) {
        db.data.open.push(id.clone());
        save(&db)?;
    }
    let password = secrets::load(&vault(&db, &profile));
    post(Msg::Open { profile: db.resolved(&profile), password, grab_keys: db.data.settings.grab_keys });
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
    // Выбрали другой логин, а пароль оставили прежний. С тем же логином его уже отвергли.
    let password = match password.as_str() {
        "" if db.resolved(&profile).user != user => secrets::load(&vault(&db, &profile)).ok_or("Введите пароль")?,
        "" => return Err("Введите пароль".into()),
        _ => password,
    };
    let grab_keys = db.data.settings.grab_keys;
    // Тот же логин, что у группы: пароль меняем ей, а не заводим подключению отдельный.
    if db.resolved(&profile).user != user {
        profile.user = user.clone();
        profile = profile.tidy()?;
        db.put(profile.clone());
        save(&db)?;
        post(Msg::Open { profile, password: Some(password.clone()), grab_keys });
    } else {
        post(Msg::Password(id.clone(), password.clone()));
    }
    let place = db.profile(&id).map_or(id.clone(), |p| vault(&db, p));
    if remember {
        secrets::save(&place, &user, &password).map_err(|e| format!("Windows не сохранила пароль: {}", e.message()))?;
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
        "span" => Msg::Span(id),
        "cad" => Msg::CtrlAltDel(id),
        "paste" => Msg::Paste(id),
        _ => return,
    });
}

/// Переносит стол на монитор: названный или соседний, если передан шаг.
#[tauri::command]
fn to_screen(id: String, screen: Option<String>, step: Option<i32>) {
    post(Msg::Screen(id, screen.map_or(To::Step(step.unwrap_or(1)), To::Name)));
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

/// Рамка окна: у стекла спокойная, без него цвет выбирает Windows.
#[tauri::command]
fn frame(window: tauri::WebviewWindow, glass: bool, dark: bool) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT};
    let color = match (glass, dark) { (false, _) => DWMWA_COLOR_DEFAULT, (_, true) => 0x0046_3f3a, _ => 0x00cd_c6c0 };
    let Ok(hwnd) = window.hwnd() else { return };
    let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &color as *const _ as _, 4) };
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
    // Запуск вместе с Windows: сидим в трее, пока не позовут.
    if std::env::args().any(|a| a == startup::ARG) {
        return;
    }
    let _ = window.show();
    let _ = window.set_focus();
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            tray::show(app);
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let dir = match std::env::var_os("MULTIRDP_DATA") {
                Some(dir) => PathBuf::from(dir),
                None => app.path().app_config_dir()?,
            };
            let store = Store::load(dir.join("data.json"));
            let window = app.get_webview_window("main").ok_or("нет главного окна")?;
            app.manage(Mutex::new(Journal::load(dir.join("journal.jsonl"))));
            let hotkeys = store.data.settings.hotkeys;
            let jump = store.data.settings.jump;
            let pin = store.data.settings.bar_pin;
            app.manage(Mutex::new(store));
            engine::start(app.handle().clone(), window.hwnd()?, hotkeys)?;
            post(Msg::Jump(jump));
            post(Msg::Pin(pin));
            let handle = app.handle().clone();
            std::thread::spawn(move || updates::run(handle));
            tray::build(app.handle())?;
            let handle = app.handle().clone();
            std::thread::spawn(move || widget::run(handle));
            Ok(())
        })
        .on_window_event(|window, event| {
            let db = || window.state::<Mutex<Store>>();
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    if window.label() == "hint" {
                        hint::hint_close(window.app_handle().clone());
                    } else if window.label() == "jump" {
                        let _ = window.hide();
                    } else if window.label() == "main" && db().lock().unwrap().data.settings.close_to_tray {
                        let _ = window.hide();
                    } else if window.label() == "main" {
                        post(Msg::Quit);
                    }
                }
                // Щёлкнули мимо: быстрый переход больше не нужен.
                WindowEvent::Focused(false) if window.label() == "jump" => {
                    let _ = window.hide();
                }
                WindowEvent::Moved(at) if window.label() == "widget" && engine::widget_ready() => {
                    pane::follow();
                    if widget::dragging() {
                        db().lock().unwrap().data.widget_at = Some((at.x, at.y));
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot, save_profile, remove_profile, reorder, save_settings, import_rdp, open, close, password, act,
            layout, fullscreen, frame, ready, open_link, updates::check_update, updates::install_update,
            hint::hint_list, hint::hint_password, hint::hint_copy, hint::hint_size, hint::hint_close,
            save_set, remove_set, go_set, to_screen, screens::screens, screens::dropped,
            export_settings, import_settings, journal, clear_journal, has_vpn, open_vpn,
            save_group, remove_group, bar::bar, jump::open_jump, autostart, set_autostart, go, hide, engine::shots, widget::reach, widget::widget_size, widget::widget_menu, widget::widget_pin,
            pane::glass_dark, pane::widget_wave, wallpaper::wallpaper
        ])
        .run(tauri::generate_context!())
        .expect("не удалось запустить приложение");
}
