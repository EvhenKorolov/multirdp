//! Виджет на экране: состояние подключений и переход к рабочему столу одним нажатием.
//! Окном управляет один фоновый поток: из синхронных команд WebView2 создавать нельзя.
use crate::{engine, pane};
use multirdp_core::place;
use multirdp_core::profiles::{Profile, Settings, Store};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::menu::{CheckMenuItem, Menu, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;

const TICK: Duration = Duration::from_millis(300);
const PROBE_EVERY: Duration = Duration::from_secs(120);
const WIDTH: f64 = 270.0;
/// Отступ от края экрана и расстояние, с которого виджет к нему притягивается.
const GAP: f64 = 16.0;
const SNAP: f64 = 48.0;
/// Прозрачность стекла по порядку настройки `widget_glass`.
const GLASS: [&str; 3] = ["Высокая", "Средняя", "Низкая"];

/// Какие серверы ответили при последней проверке.
static REACH: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);
/// Виджет тащат мышью, место после этого ещё не разобрали.
static DRAGGED: AtomicBool = AtomicBool::new(false);

fn button_down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 }
}

/// Окно двигает пользователь, а не программа и не Windows.
pub fn dragging() -> bool {
    let now = button_down();
    if now {
        DRAGGED.store(true, Ordering::Relaxed);
    }
    now
}

/// Меняет настройки вне страницы и рассылает их всем окнам.
pub fn change(app: &AppHandle, edit: impl FnOnce(&mut Settings)) {
    let settings = {
        let db = app.state::<Mutex<Store>>();
        let mut db = db.lock().unwrap();
        edit(&mut db.data.settings);
        let _ = db.save();
        db.data.settings.clone()
    };
    let _ = app.emit("settings", settings);
}

pub fn run(app: AppHandle) {
    let (mut probed, mut top) = (None::<Instant>, None);
    let mut written = app.state::<Mutex<Store>>().lock().unwrap().data.widget_at;
    let mut asked: Vec<(String, String, u16)> = vec![];
    loop {
        pane::set_level(app.state::<Mutex<Store>>().lock().unwrap().data.settings.widget_glass);
        if DRAGGED.load(Ordering::Relaxed) && !button_down() {
            dropped(&app);
        }
        let (settings, profiles, at) = {
            let db = app.state::<Mutex<Store>>();
            let db = db.lock().unwrap();
            (db.data.settings.clone(), db.data.profiles.clone(), db.data.widget_at)
        };
        let window = app.get_webview_window("widget");
        engine::set_live(settings.widget && settings.widget_tiles && engine::widget_ready());
        match (settings.widget, window) {
            (true, None) => {
                if let Ok(w) = create(&app) {
                    settle(&w);
                    if let Ok(h) = w.hwnd() {
                        pane::attach(&app, h);
                    }
                    top = None;
                }
            }
            (true, Some(w)) => {
                if top != Some(settings.widget_top) {
                    top = Some(settings.widget_top);
                    let _ = w.set_always_on_top(settings.widget_top);
                }
                // Поверх игры, фильма или рабочего стола во весь экран виджет не нужен.
                let want = engine::widget_ready() && !(settings.widget_top && unsafe { covered(&w) });
                // Мониторы, масштаб и панель задач могли поменяться.
                settle(&w);
                if w.is_visible().unwrap_or(false) != want {
                    float(&w, want);
                    pane::follow();
                }
            }
            (false, Some(w)) => {
                engine::set_widget_ready(false);
                pane::detach();
                let _ = w.destroy();
            }
            (false, None) => {}
        }
        // Перетаскивание присылает десятки координат в секунду, пишем только последние.
        if at != written {
            written = at;
            let _ = app.state::<Mutex<Store>>().lock().unwrap().save();
        }

        let seen = settings.widget
            || app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(true));
        let list: Vec<_> = profiles.iter().map(|p| { let (h, port) = p.probe_target(); (p.id.clone(), h, port) }).collect();
        if !settings.probe {
            if probed.take().is_some() {
                publish(&app, HashMap::new());
            }
        } else if seen && (list != asked || probed.is_none_or(|t| t.elapsed() > PROBE_EVERY)) {
            probed = Some(Instant::now());
            asked = list;
            let app = app.clone();
            std::thread::spawn(move || publish(&app, probe(profiles)));
        }
        std::thread::sleep(TICK);
    }
}

/// Открытые подключения не трогаем: их состояние и так известно.
fn probe(profiles: Vec<Profile>) -> HashMap<String, bool> {
    let open = engine::statuses();
    let jobs: Vec<_> = profiles
        .into_iter()
        .filter(|p| !open.iter().any(|s| s.id == p.id))
        .map(|p| std::thread::spawn(move || (p.id.clone(), engine::reachable(&p.probe_target(), Duration::from_secs(4)))))
        .collect();
    jobs.into_iter().filter_map(|j| j.join().ok()).collect()
}

fn publish(app: &AppHandle, found: HashMap<String, bool>) {
    let _ = app.emit("reach", &found);
    *REACH.lock().unwrap() = Some(found);
}

#[tauri::command]
pub fn reach() -> HashMap<String, bool> {
    REACH.lock().unwrap().clone().unwrap_or_default()
}

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, "widget", WebviewUrl::App("widget.html".into()))
        .title("MultiRDP: виджет")
        .inner_size(WIDTH, 160.0)
        .decorations(false)
        // Стекло, тень и скругления рисует окно позади, см. pane.rs.
        .transparent(true)
        .shadow(false)
        // Иначе стекло показывало бы сам виджет, а не то, что за ним.
        .content_protected(true)
        .resizable(false)
        .skip_taskbar(true)
        .focusable(false)
        .focused(false)
        .visible(false)
        .build()
}

/// Показывает и прячет окошко поверх чужой работы. Обычный show забрал бы фокус
/// у того, что пользователь сейчас печатает.
pub fn float(w: &WebviewWindow, on: bool) {
    if let Ok(h) = w.hwnd() {
        let _ = unsafe { ShowWindow(h, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    }
}

fn work(monitor: HMONITOR) -> RECT {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut m) };
    m.rcWork
}

fn area(monitor: HMONITOR) -> place::Area {
    let r = work(monitor);
    (r.left, r.top, r.right, r.bottom)
}

/// Ставит виджет, где он должен быть: у выбранного края или где оставили. Если тот монитор
/// отключён, берёт другой, а прежнее место не забывает: монитор может вернуться.
fn settle(w: &WebviewWindow) {
    if DRAGGED.load(Ordering::Relaxed) {
        return;
    }
    let (at, pin) = {
        let db = w.state::<Mutex<Store>>();
        let db = db.lock().unwrap();
        (db.data.widget_at, db.data.settings.widget_pin)
    };
    let (Ok(size), Ok(now)) = (w.outer_size(), w.outer_position()) else { return };
    let size = (size.width as i32, size.height as i32);
    let point = at.map_or(POINT::default(), |(x, y)| POINT { x: x + 40, y: y + 20 });
    let known = at.is_some() && !unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONULL) }.is_invalid();
    let area = area(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) });
    let to = match at {
        // Список вырос: нижний край не должен уйти за экран.
        Some((x, y)) if pin == 0 && known => (x, y.min(area.3 - size.1).max(area.1)),
        _ => place::spot(area, size, px(w, GAP), if pin == 0 { place::TOP_RIGHT } else { pin }),
    };
    if (now.x, now.y) != to {
        let _ = w.set_position(PhysicalPosition::new(to.0, to.1));
    }
}

fn px(w: &WebviewWindow, v: f64) -> i32 {
    (v * w.scale_factor().unwrap_or(1.0)) as i32
}

/// Виджет отпустили: рядом с краем он закрепляется, иначе остаётся на месте.
fn dropped(app: &AppHandle) {
    DRAGGED.store(false, Ordering::Relaxed);
    let Some(w) = app.get_webview_window("widget") else { return };
    let (Ok(own), Ok(size)) = (w.hwnd(), w.outer_size()) else { return };
    let (at, before) = {
        let db = app.state::<Mutex<Store>>();
        let db = db.lock().unwrap();
        (db.data.widget_at, db.data.settings.widget_pin)
    };
    let Some(at) = at else { return };
    let area = area(unsafe { MonitorFromWindow(own, MONITOR_DEFAULTTONEAREST) });
    let pin = place::nearest(area, (size.width as i32, size.height as i32), px(&w, GAP), px(&w, SNAP), at);
    if pin != before {
        change(app, |s| s.widget_pin = pin);
    }
}

/// Закрепляет на том мониторе, где виджет сейчас. 0: открепить и оставить где стоит.
#[tauri::command]
pub fn widget_pin(app: AppHandle, pin: u8) {
    if let Some(w) = app.get_webview_window("widget") {
        if let Ok(at) = w.outer_position() {
            app.state::<Mutex<Store>>().lock().unwrap().data.widget_at = Some((at.x, at.y));
        }
    }
    change(&app, |s| s.widget_pin = pin.min(8));
    if let Some(w) = app.get_webview_window("widget") {
        settle(&w);
    }
}

/// Меню по правой кнопке. Из потока, чтобы страница не ждала, пока оно открыто.
#[tauri::command]
pub fn widget_menu(window: WebviewWindow) {
    std::thread::spawn(move || {
        let w = window.clone();
        let _ = window.run_on_main_thread(move || {
            if let Ok(menu) = menu(w.app_handle()) {
                let _ = w.popup_menu(&menu);
            }
        });
    });
}

fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let s = app.state::<Mutex<Store>>().lock().unwrap().data.settings.clone();
    let check = |id: String, text: &str, on: bool| CheckMenuItem::with_id(app, format!("wid:{id}"), text, true, on, None::<&str>);
    let pin = Submenu::new(app, "Закрепить", true)?;
    for (i, name) in place::NAMES.iter().enumerate() {
        pin.append(&check(format!("pin{}", i + 1), name, s.widget_pin as usize == i + 1)?)?;
    }
    pin.append(&PredefinedMenuItem::separator(app)?)?;
    pin.append(&check("pin0".into(), "Свободно", s.widget_pin == 0)?)?;
    let glass = Submenu::new(app, "Прозрачность", true)?;
    for (i, name) in GLASS.iter().enumerate() {
        glass.append(&check(format!("glass{i}"), name, s.widget_glass as usize == i)?)?;
    }
    Menu::with_items(app, &[
        &pin,
        &check("lock".into(), "Запретить перетаскивание", s.widget_lock)?,
        &glass,
        &check("top".into(), "Поверх других окон", s.widget_top)?,
        &check("tiles".into(), "Картинки рабочих столов", s.widget_tiles)?,
        &PredefinedMenuItem::separator(app)?,
        &check("off".into(), "Убрать виджет", false)?,
    ])
}

/// Выбрали пункт меню виджета.
pub fn chosen(app: &AppHandle, what: &str) {
    match what {
        "lock" => change(app, |s| s.widget_lock ^= true),
        "top" => change(app, |s| s.widget_top ^= true),
        "tiles" => change(app, |s| s.widget_tiles ^= true),
        "off" => {
            change(app, |s| s.widget = false);
            crate::tray::update(app);
        }
        _ => {
            if let Some(pin) = what.strip_prefix("pin").and_then(|n| n.parse().ok()) {
                widget_pin(app.clone(), pin);
            } else if let Some(level) = what.strip_prefix("glass").and_then(|n| n.parse().ok()) {
                change(app, |s| s.widget_glass = level);
            }
        }
    }
}

/// На мониторе виджета активное окно занимает весь экран.
unsafe fn covered(w: &WebviewWindow) -> bool {
    let Ok(own) = w.hwnd() else { return false };
    let top = GetForegroundWindow();
    let mut class = [0u16; 32];
    let n = GetClassNameW(top, &mut class).max(0) as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    if top.is_invalid() || top == own || class == "Progman" || class == "WorkerW" {
        return false;
    }
    let screen = |h: HWND| MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
    let (mut r, mut m) = (RECT::default(), MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
    let _ = GetWindowRect(top, &mut r);
    let _ = GetMonitorInfoW(screen(top), &mut m);
    let all = m.rcMonitor;
    screen(top) == screen(own) && r.left <= all.left && r.top <= all.top && r.right >= all.right && r.bottom >= all.bottom
        // Развёрнутое окно с рамкой тоже шире экрана, но панель задач под ним видна.
        && !IsZoomed(top).as_bool()
}

/// Страница виджета нарисована и знает свою высоту.
#[tauri::command]
pub fn widget_size(window: WebviewWindow, height: f64) {
    let Ok(own) = window.hwnd() else { return };
    let r = work(unsafe { MonitorFromWindow(own, MONITOR_DEFAULTTONEAREST) });
    let k = window.scale_factor().unwrap_or(1.0);
    let height = height.min((r.bottom - r.top) as f64 / k - 16.0).max(60.0);
    let _ = window.set_size(tauri::LogicalSize::new(WIDTH, height));
    settle(&window);
    pane::follow();
    engine::set_widget_ready(true);
}
