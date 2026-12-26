//! Панель у верхнего края, пока рабочий стол открыт своим окном на весь экран.
//! Без неё из стола на всех мониторах было бы не выйти мышью.
use crate::engine::{post, Msg, To};
use crate::widget::float;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};
use windows::Win32::Foundation::RECT;

const SIZE: (f64, f64) = (860.0, 44.0);

/// Готовит окно заранее. Из главного потока WebView2 создавать нельзя.
pub fn prepare(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if app.get_webview_window("bar").is_none() {
            let _ = WebviewWindowBuilder::new(&app, "bar", WebviewUrl::App("bar.html".into()))
                .title("MultiRDP: панель")
                .inner_size(SIZE.0, SIZE.1)
                .decorations(false)
                .resizable(false)
                .skip_taskbar(true)
                .always_on_top(true)
                .focusable(false)
                .focused(false)
                .visible(false)
                .build();
        }
    });
}

/// Показывает панель по центру верхнего края монитора. Возвращает её место.
pub fn show(app: &AppHandle, screen: RECT, id: &str, name: &str, mark: &str) -> Option<RECT> {
    let w = app.get_webview_window("bar")?;
    let monitors = w.available_monitors().ok()?;
    let _ = w.emit("bar", (id, name, monitors.len(), mark));
    let k = monitors.iter().find(|m| m.position().x == screen.left && m.position().y == screen.top)?.scale_factor();
    let (width, height) = ((SIZE.0 * k) as i32, (SIZE.1 * k) as i32);
    let left = screen.left + (screen.right - screen.left - width) / 2;
    let _ = w.set_position(PhysicalPosition::new(left, screen.top));
    float(&w, true);
    Some(RECT { left, top: screen.top, right: left + width, bottom: screen.top + height })
}

pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("bar") {
        float(&w, false);
    }
}

#[tauri::command]
pub fn bar(app: AppHandle, id: String, what: String) {
    match what.as_str() {
        "window" => post(Msg::Toggle(id)),
        "paste" => post(Msg::Paste(id)),
        "screen" => post(Msg::Screen(id, To::Step(1))),
        "min" => post(Msg::Minimize(id)),
        "attach" => {
            crate::tray::show(&app);
            post(Msg::Attach(id));
        }
        // Закрывает страница: у неё свой список открытых.
        "close" => drop(app.emit("close", id)),
        _ => {}
    }
}
