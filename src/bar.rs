//! Панель у верхнего края, пока рабочий стол открыт своим окном на весь экран.
//! Без неё из стола на всех мониторах было бы не выйти мышью. У каждого стола панель своя.
use crate::engine::{post, Msg, To};
use crate::widget::float;
use multirdp_core::profiles::Store;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;

const WIDTH: f64 = 980.0;
pub const HEIGHT: i32 = 44;

fn find(app: &AppHandle, id: &str) -> Option<WebviewWindow> {
    app.get_webview_window(&format!("bar-{id}"))
}

/// Готовит окно заранее. Из главного потока WebView2 создавать нельзя.
pub fn prepare(app: &AppHandle, id: &str) {
    let (app, id) = (app.clone(), id.to_string());
    std::thread::spawn(move || {
        if find(&app, &id).is_none() {
            let _ = WebviewWindowBuilder::new(&app, format!("bar-{id}"), WebviewUrl::App("bar.html".into()))
                .title("MultiRDP: панель")
                .inner_size(WIDTH, HEIGHT as f64)
                .decorations(false)
                .resizable(false)
                .skip_taskbar(true)
                .focusable(false)
                .focused(false)
                .visible(false)
                .build();
        }
    });
}

/// Показывает панель у верхнего края монитора: посередине или во всю ширину. Возвращает её место.
/// Окно стола становится владельцем панели, поэтому она всегда над ним, но не над чужими окнами.
pub fn show(app: &AppHandle, id: &str, frame: HWND, screen: RECT, wide: bool) -> Option<RECT> {
    let w = find(app, id)?;
    let k = w.available_monitors().ok()?.iter().find(|m| m.position().x == screen.left && m.position().y == screen.top)?.scale_factor();
    let full = screen.right - screen.left;
    let width = if wide { full } else { ((WIDTH * k) as i32).min(full) };
    let (left, height) = (screen.left + (full - width) / 2, (HEIGHT as f64 * k) as i32);
    let hwnd = w.hwnd().ok()?;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, frame.0 as isize);
        // Дважды: на мониторе с другим масштабом размер окна меняется после переноса.
        for _ in 0..2 {
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), left, screen.top, width, height, SWP_NOACTIVATE);
        }
    }
    float(&w, true);
    Some(RECT { left, top: screen.top, right: left + width, bottom: screen.top + height })
}

pub fn hide(app: &AppHandle, id: &str) {
    if let Some(w) = find(app, id) {
        float(&w, false);
    }
}

/// Окно стола закрывается: вместе с владельцем Windows удалила бы и панель.
pub fn release(app: &AppHandle, id: &str) {
    if let Some(w) = find(app, id) {
        float(&w, false);
        if let Ok(hwnd) = w.hwnd() {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, 0) };
        }
    }
}

/// Стол закрыт совсем, панель больше не нужна.
pub fn remove(app: &AppHandle, id: &str) {
    if let Some(w) = find(app, id) {
        let _ = w.destroy();
    }
}

#[tauri::command]
pub fn bar(app: AppHandle, id: String, what: String) {
    match what.as_str() {
        "window" => post(Msg::Toggle(id)),
        "paste" => post(Msg::Paste(id)),
        "screen" => post(Msg::Screen(id, To::Step(1))),
        "jump" => crate::jump::toggle(&app),
        "min" => post(Msg::Minimize(id)),
        "pin" => {
            let settings = {
                let db = app.state::<Mutex<Store>>();
                let mut db = db.lock().unwrap();
                db.data.settings.bar_pin ^= true;
                let _ = db.save();
                db.data.settings.clone()
            };
            post(Msg::Pin(settings.bar_pin));
            let _ = app.emit("settings", settings);
        }
        "attach" => {
            crate::tray::show(&app);
            post(Msg::Attach(id));
        }
        // Закрывает страница: у неё свой список открытых.
        "close" => drop(app.emit("close", id)),
        _ => {}
    }
}
