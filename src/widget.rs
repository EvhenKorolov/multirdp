//! Виджет на экране: состояние подключений и переход к рабочему столу одним нажатием.
//! Окном управляет один фоновый поток: из синхронных команд WebView2 создавать нельзя.
use crate::engine;
use multirdp_core::profiles::{Profile, Store};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TICK: Duration = Duration::from_millis(300);
const PROBE_EVERY: Duration = Duration::from_secs(120);
const WIDTH: f64 = 270.0;

/// Какие серверы ответили при последней проверке.
static REACH: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);

pub fn run(app: AppHandle) {
    let (mut probed, mut top) = (None::<Instant>, None);
    let mut written = app.state::<Mutex<Store>>().lock().unwrap().data.widget_at;
    let mut asked: Vec<(String, String, u16)> = vec![];
    loop {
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
                    place(&w, at);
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
                if w.is_visible().unwrap_or(false) != want {
                    float(&w, want);
                }
            }
            (false, Some(w)) => {
                engine::set_widget_ready(false);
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

/// Прежнее место, а если того монитора уже нет, правый верхний угол основного.
fn place(w: &WebviewWindow, at: Option<(i32, i32)>) {
    let there = at.filter(|&(x, y)| !unsafe { MonitorFromPoint(POINT { x: x + 40, y: y + 20 }, MONITOR_DEFAULTTONULL) }.is_invalid());
    let (x, y) = there.unwrap_or_else(|| {
        let r = work(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) });
        let width = w.outer_size().map_or(WIDTH as i32, |s| s.width as i32);
        (r.right - width - 20, r.top + 20)
    });
    let _ = w.set_position(PhysicalPosition::new(x, y));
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
    if let Ok(at) = window.outer_position() {
        let bottom = at.y + (height * k).round() as i32;
        if bottom > r.bottom && at.y > r.top {
            let _ = window.set_position(PhysicalPosition::new(at.x, (r.bottom - (height * k).round() as i32).max(r.top)));
        }
    }
    engine::set_widget_ready(true);
}
